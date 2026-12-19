//! Slippage guard: reject a fill whose adverse slippage exceeds a cap.
//!
//! Slippage is measured against a reference price (the quote, signal, or
//! decision price the order was based on) in basis points (bps), where
//! 100 bps = 1%. Slippage is *adverse* when the fill is worse than the
//! reference: a buy filled above the reference, or a sell filled below it.
//! A fill better than the reference has negative (favourable) signed
//! slippage and is normally always accepted.
//!
//! A fill is rejected only when adverse slippage *exceeds* the configured
//! cap; a fill exactly at the cap is accepted. An optional warning band
//! flags fills that are inside the cap but close to it, and an optional
//! strict mode also rejects implausibly favourable fills, which usually
//! indicate stale or corrupt price data rather than a genuine bargain.
//!
//! This module is pure, deterministic logic: no I/O, no clock, no network,
//! and no order placement. It only answers "is this fill acceptable, and
//! how bad was the slippage?". Both a floating-point price API and an
//! exact integer (scaled-price) API are provided; the integer API compares
//! by cross-multiplication, so a fill a fraction of a basis point over the
//! cap is still rejected.

use std::fmt;

/// Basis points in 100%: 10,000 bps = a price ratio of 1.0.
pub const BPS_DENOMINATOR: f64 = 10_000.0;

/// Largest slippage cap (bps) a configuration may carry: 100,000 bps =
/// 1,000%. Caps above this are treated as configuration errors.
pub const MAX_CAP_BPS: u32 = 100_000;

/// Reported slippage saturates at this magnitude (bps) so that extreme or
/// overflowing price ratios stay finite in decisions and statistics.
pub const MAX_REPORTED_BPS: f64 = 10_000_000.0;

/// Tolerance (bps) applied at the cap boundary so that a fill computed to
/// be exactly at the cap is not rejected by floating-point noise.
pub const CAP_EPSILON_BPS: f64 = 1e-9;

/// Side of the trade a fill belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Side {
    /// Buying: adverse when the fill price is above the reference.
    #[default]
    Buy,
    /// Selling: adverse when the fill price is below the reference.
    Sell,
}

impl Side {
    /// The opposite side.
    pub fn opposite(&self) -> Self {
        match self {
            Self::Buy => Self::Sell,
            Self::Sell => Self::Buy,
        }
    }

    /// Whether this is a buy.
    pub fn is_buy(&self) -> bool {
        matches!(self, Self::Buy)
    }

    /// Whether this is a sell.
    pub fn is_sell(&self) -> bool {
        matches!(self, Self::Sell)
    }

    /// Sign applied to `(fill - reference)` to get adverse movement:
    /// `+1.0` for buys, `-1.0` for sells.
    pub fn adverse_sign(&self) -> f64 {
        match self {
            Self::Buy => 1.0,
            Self::Sell => -1.0,
        }
    }
}

impl fmt::Display for Side {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Buy => "buy",
            Self::Sell => "sell",
        })
    }
}

/// Configuration for a [`SlippageGuard`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SlippageConfig {
    /// Maximum tolerated adverse slippage in basis points. A fill whose
    /// adverse slippage exceeds this is rejected; exactly at the cap is
    /// accepted. `0` tolerates no adverse slippage at all.
    pub max_slippage_bps: u32,
    /// Adverse slippage (bps) at or above which an accepted fill is
    /// flagged with a warning. `0` disables warnings. Must not exceed
    /// `max_slippage_bps` when non-zero.
    pub warn_slippage_bps: u32,
    /// Whether malformed prices (zero, negative, NaN, infinite) or a
    /// malformed quantity cause rejection. When `false`, such fills are
    /// reported as invalid but still accepted; the safe default is `true`.
    pub reject_invalid_input: bool,
    /// Whether a fill favourable by more than the cap is also rejected.
    /// Such fills usually mean the reference price was stale or corrupt.
    pub reject_favourable_beyond_cap: bool,
}

impl Default for SlippageConfig {
    fn default() -> Self {
        Self {
            max_slippage_bps: 50,
            warn_slippage_bps: 25,
            reject_invalid_input: true,
            reject_favourable_beyond_cap: false,
        }
    }
}

/// Why a slippage configuration was rejected by [`SlippageConfig::validate`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SlippageConfigError {
    /// `max_slippage_bps` exceeded [`MAX_CAP_BPS`].
    CapTooLarge,
    /// `warn_slippage_bps` was non-zero but above `max_slippage_bps`.
    WarnAboveCap,
}

impl fmt::Display for SlippageConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let message = match self {
            Self::CapTooLarge => "max_slippage_bps must be at most 100000",
            Self::WarnAboveCap => {
                "warn_slippage_bps must be 0 (disabled) or at most max_slippage_bps"
            }
        };
        f.write_str(message)
    }
}

impl std::error::Error for SlippageConfigError {}

impl SlippageConfig {
    /// Checks the configuration for values that cannot be honoured.
    ///
    /// # Errors
    ///
    /// Returns the first [`SlippageConfigError`] found.
    pub fn validate(&self) -> Result<(), SlippageConfigError> {
        if self.max_slippage_bps > MAX_CAP_BPS {
            return Err(SlippageConfigError::CapTooLarge);
        }
        if self.warn_slippage_bps != 0 && self.warn_slippage_bps > self.max_slippage_bps {
            return Err(SlippageConfigError::WarnAboveCap);
        }
        Ok(())
    }

    /// Returns a copy clamped into the valid range, for callers that prefer
    /// "always run" over rejecting a configuration.
    pub fn sanitized(&self) -> Self {
        let mut config = *self;
        config.max_slippage_bps = config.max_slippage_bps.min(MAX_CAP_BPS);
        if config.warn_slippage_bps > config.max_slippage_bps {
            config.warn_slippage_bps = config.max_slippage_bps;
        }
        config
    }

    /// Cap as a price fraction: 50 bps becomes `0.005`.
    pub fn cap_fraction(&self) -> f64 {
        bps_to_fraction(self.max_slippage_bps)
    }
}

/// Converts basis points to a fraction: 100 bps becomes `0.01`.
pub fn bps_to_fraction(bps: u32) -> f64 {
    f64::from(bps) / BPS_DENOMINATOR
}

/// Converts a fraction to basis points, saturating and returning `0` for
/// negative or non-finite input: `0.01` becomes `100`.
pub fn fraction_to_bps(fraction: f64) -> u32 {
    if !fraction.is_finite() || fraction <= 0.0 {
        return 0;
    }
    let bps = (fraction * BPS_DENOMINATOR).round();
    if bps >= f64::from(u32::MAX) {
        u32::MAX
    } else {
        bps as u32
    }
}

/// Whether a price can be used at all: finite and strictly positive.
pub fn is_valid_price(price: f64) -> bool {
    price.is_finite() && price > 0.0
}

/// Clamps a reported bps value into the finite reporting range.
pub fn saturate_bps(bps: f64) -> f64 {
    if bps.is_nan() {
        0.0
    } else {
        bps.clamp(-MAX_REPORTED_BPS, MAX_REPORTED_BPS)
    }
}

/// Signed adverse slippage in bps: positive when the fill is worse than
/// the reference, negative when it is better, `0` when equal.
///
/// Returns `None` when either price is invalid (non-finite or not
/// positive). The result saturates at [`MAX_REPORTED_BPS`] in magnitude.
pub fn signed_adverse_bps(side: Side, reference_price: f64, fill_price: f64) -> Option<f64> {
    if !is_valid_price(reference_price) || !is_valid_price(fill_price) {
        return None;
    }
    let movement = side.adverse_sign() * (fill_price - reference_price);
    Some(saturate_bps(movement / reference_price * BPS_DENOMINATOR))
}

/// Adverse slippage magnitude in bps: the signed value floored at `0`, so
/// favourable fills report `0`. `None` for invalid prices.
pub fn adverse_bps(side: Side, reference_price: f64, fill_price: f64) -> Option<f64> {
    signed_adverse_bps(side, reference_price, fill_price).map(|bps| bps.max(0.0))
}

/// Worst fill price still accepted under `cap_bps`: for a buy the highest
/// payable price, for a sell the lowest acceptable proceeds. A sell limit
/// floors at `0` when the cap is 100% or more. `None` for an invalid
/// reference price.
pub fn limit_price(side: Side, reference_price: f64, cap_bps: u32) -> Option<f64> {
    if !is_valid_price(reference_price) {
        return None;
    }
    let fraction = bps_to_fraction(cap_bps.min(MAX_CAP_BPS));
    let limit = match side {
        Side::Buy => reference_price * (1.0 + fraction),
        Side::Sell => reference_price * (1.0 - fraction),
    };
    if limit.is_finite() {
        Some(limit.max(0.0))
    } else {
        Some(f64::MAX)
    }
}

/// Acceptable fill-price range `(low, high)` around a reference under
/// `cap_bps`, covering both sides. `None` for an invalid reference price.
pub fn acceptable_price_range(reference_price: f64, cap_bps: u32) -> Option<(f64, f64)> {
    let low = limit_price(Side::Sell, reference_price, cap_bps)?;
    let high = limit_price(Side::Buy, reference_price, cap_bps)?;
    Some((low, high))
}

/// Outcome category of a slippage check.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum SlippageVerdict {
    /// Inside the cap (and below any warning band).
    #[default]
    Accepted,
    /// Accepted, but adverse slippage reached the warning band.
    Warning,
    /// Rejected: slippage exceeded what the configuration tolerates.
    Rejected,
    /// Prices or quantity were malformed; acceptance follows
    /// `reject_invalid_input` in the configuration.
    InvalidInput,
}

impl fmt::Display for SlippageVerdict {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let text = match self {
            Self::Accepted => "accepted",
            Self::Warning => "warning",
            Self::Rejected => "rejected",
            Self::InvalidInput => "invalid input",
        };
        f.write_str(text)
    }
}

/// Why a fill received its verdict.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum SlippageReason {
    /// Adverse slippage was below the warning band (or favourable).
    #[default]
    WithinCap,
    /// Adverse slippage reached the warning band but not the cap.
    NearCap,
    /// Adverse slippage exceeded the cap.
    ExceedsCap,
    /// Fill was favourable by more than the cap in strict mode.
    FavourableBeyondCap,
    /// Reference price was zero, negative, NaN, or infinite.
    InvalidReferencePrice,
    /// Fill price was zero, negative, NaN, or infinite.
    InvalidFillPrice,
    /// Quantity was zero, negative, NaN, or infinite.
    InvalidQuantity,
}

impl fmt::Display for SlippageReason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let text = match self {
            Self::WithinCap => "within slippage cap",
            Self::NearCap => "near slippage cap",
            Self::ExceedsCap => "adverse slippage exceeds cap",
            Self::FavourableBeyondCap => "favourable slippage exceeds cap",
            Self::InvalidReferencePrice => "invalid reference price",
            Self::InvalidFillPrice => "invalid fill price",
            Self::InvalidQuantity => "invalid quantity",
        };
        f.write_str(text)
    }
}

/// One fill to check, including its quantity for cost reporting.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FillAttempt {
    /// Side of the trade.
    pub side: Side,
    /// Price the order decision was based on.
    pub reference_price: f64,
    /// Price actually filled at.
    pub fill_price: f64,
    /// Filled quantity in base units; must be finite and positive.
    pub quantity: f64,
}

impl FillAttempt {
    /// Creates an attempt with a quantity of one unit.
    pub fn new(side: Side, reference_price: f64, fill_price: f64) -> Self {
        Self {
            side,
            reference_price,
            fill_price,
            quantity: 1.0,
        }
    }

    /// Returns a copy with the given quantity.
    pub fn with_quantity(&self, quantity: f64) -> Self {
        let mut attempt = *self;
        attempt.quantity = quantity;
        attempt
    }
}

/// The answer to "is this fill acceptable?".
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SlippageDecision {
    /// Whether the fill may be accepted. Warnings are accepted; invalid
    /// input follows the configuration.
    pub accepted: bool,
    /// Outcome category.
    pub verdict: SlippageVerdict,
    /// Why this verdict was reached.
    pub reason: SlippageReason,
    /// Side that was checked.
    pub side: Side,
    /// Reference price as supplied.
    pub reference_price: f64,
    /// Fill price as supplied.
    pub fill_price: f64,
    /// Quantity the cost figures are based on (`1.0` for a bare check).
    pub quantity: f64,
    /// Signed adverse slippage in bps (negative is favourable). `0` when
    /// the input was invalid.
    pub signed_slippage_bps: f64,
    /// Adverse slippage magnitude in bps, floored at `0`.
    pub adverse_slippage_bps: f64,
    /// How far adverse slippage went past the cap, in bps; `0` inside it.
    pub excess_bps: f64,
    /// Cap (bps) the fill was checked against.
    pub cap_bps: u32,
    /// Worst still-accepted fill price under the cap, if computable.
    pub limit_price: Option<f64>,
    /// Adverse price movement per unit (never negative).
    pub adverse_price_diff: f64,
    /// Total adverse cost: `adverse_price_diff * quantity`, saturating to
    /// a finite value. Favourable fills cost `0`.
    pub adverse_cost: f64,
}

impl SlippageDecision {
    /// Whether the fill was rejected outright (invalid input that the
    /// configuration accepts does not count).
    pub fn is_rejected(&self) -> bool {
        !self.accepted
    }

    /// Whether the fill was accepted with a warning.
    pub fn is_warning(&self) -> bool {
        self.verdict == SlippageVerdict::Warning
    }
}

/// Builds an invalid-input decision for `attempt` under `config`.
pub fn invalid_decision(
    config: &SlippageConfig,
    attempt: &FillAttempt,
    reason: SlippageReason,
) -> SlippageDecision {
    SlippageDecision {
        accepted: !config.reject_invalid_input,
        verdict: SlippageVerdict::InvalidInput,
        reason,
        side: attempt.side,
        reference_price: attempt.reference_price,
        fill_price: attempt.fill_price,
        quantity: attempt.quantity,
        signed_slippage_bps: 0.0,
        adverse_slippage_bps: 0.0,
        excess_bps: 0.0,
        cap_bps: config.max_slippage_bps,
        limit_price: limit_price(
            attempt.side,
            attempt.reference_price,
            config.max_slippage_bps,
        ),
        adverse_price_diff: 0.0,
        adverse_cost: 0.0,
    }
}

/// Checks one fill attempt against a configuration, without recording it.
///
/// The configuration is sanitized first, so an out-of-range cap or warning
/// band can never widen what is accepted beyond the documented limits.
pub fn check_attempt(config: &SlippageConfig, attempt: &FillAttempt) -> SlippageDecision {
    let config = config.sanitized();
    if !is_valid_price(attempt.reference_price) {
        return invalid_decision(&config, attempt, SlippageReason::InvalidReferencePrice);
    }
    if !is_valid_price(attempt.fill_price) {
        return invalid_decision(&config, attempt, SlippageReason::InvalidFillPrice);
    }
    if !attempt.quantity.is_finite() || attempt.quantity <= 0.0 {
        return invalid_decision(&config, attempt, SlippageReason::InvalidQuantity);
    }

    let signed = signed_adverse_bps(attempt.side, attempt.reference_price, attempt.fill_price)
        .unwrap_or(0.0);
    let adverse = signed.max(0.0);
    let cap = f64::from(config.max_slippage_bps);
    let adverse_diff =
        (attempt.side.adverse_sign() * (attempt.fill_price - attempt.reference_price)).max(0.0);
    let cost = adverse_diff * attempt.quantity;

    let (verdict, reason) = if adverse > cap + CAP_EPSILON_BPS {
        (SlippageVerdict::Rejected, SlippageReason::ExceedsCap)
    } else if config.reject_favourable_beyond_cap && signed < -(cap + CAP_EPSILON_BPS) {
        (
            SlippageVerdict::Rejected,
            SlippageReason::FavourableBeyondCap,
        )
    } else if config.warn_slippage_bps != 0
        && adverse + CAP_EPSILON_BPS >= f64::from(config.warn_slippage_bps)
    {
        (SlippageVerdict::Warning, SlippageReason::NearCap)
    } else {
        (SlippageVerdict::Accepted, SlippageReason::WithinCap)
    };

    SlippageDecision {
        accepted: verdict != SlippageVerdict::Rejected,
        verdict,
        reason,
        side: attempt.side,
        reference_price: attempt.reference_price,
        fill_price: attempt.fill_price,
        quantity: attempt.quantity,
        signed_slippage_bps: signed,
        adverse_slippage_bps: adverse,
        excess_bps: (adverse - cap).max(0.0),
        cap_bps: config.max_slippage_bps,
        limit_price: limit_price(
            attempt.side,
            attempt.reference_price,
            config.max_slippage_bps,
        ),
        adverse_price_diff: if adverse_diff.is_finite() {
            adverse_diff
        } else {
            f64::MAX
        },
        adverse_cost: if cost.is_finite() { cost } else { f64::MAX },
    }
}

/// Checks a single fill price against a reference price, per unit.
///
/// Equivalent to [`check_attempt`] with a quantity of `1.0`.
pub fn check_fill(
    config: &SlippageConfig,
    side: Side,
    reference_price: f64,
    fill_price: f64,
) -> SlippageDecision {
    check_attempt(config, &FillAttempt::new(side, reference_price, fill_price))
}

/// Signed adverse slippage in bps for scaled integer prices (for example
/// price ticks or price times 10^8), rounded away from zero so the
/// magnitude is never understated. `None` when either price is zero.
pub fn signed_adverse_bps_scaled(
    side: Side,
    reference_scaled: u64,
    fill_scaled: u64,
) -> Option<i64> {
    if reference_scaled == 0 || fill_scaled == 0 {
        return None;
    }
    let diff = match side {
        Side::Buy => i128::from(fill_scaled) - i128::from(reference_scaled),
        Side::Sell => i128::from(reference_scaled) - i128::from(fill_scaled),
    };
    let numerator = diff * i128::from(10_000_u32);
    let denominator = i128::from(reference_scaled);
    let magnitude = (numerator.abs() + denominator - 1) / denominator;
    let signed = if numerator < 0 { -magnitude } else { magnitude };
    Some(i64::try_from(signed).unwrap_or(if signed < 0 { i64::MIN } else { i64::MAX }))
}

/// Worst still-accepted scaled fill price under `cap_bps`, rounded so the
/// limit itself never breaches the cap. `None` for a zero reference.
pub fn limit_price_scaled(side: Side, reference_scaled: u64, cap_bps: u32) -> Option<u64> {
    if reference_scaled == 0 {
        return None;
    }
    let reference = u128::from(reference_scaled);
    let cap = u128::from(cap_bps.min(MAX_CAP_BPS));
    let limit = match side {
        Side::Buy => reference + reference * cap / 10_000,
        Side::Sell => {
            if cap >= 10_000 {
                0
            } else {
                // Ceiling division keeps the floor price inside the cap.
                (reference * (10_000 - cap)).div_ceil(10_000)
            }
        }
    };
    Some(u64::try_from(limit).unwrap_or(u64::MAX))
}

/// Result of checking scaled integer prices; see [`check_fill_scaled`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScaledSlippageDecision {
    /// Whether the fill may be accepted.
    pub accepted: bool,
    /// Outcome category.
    pub verdict: SlippageVerdict,
    /// Why this verdict was reached.
    pub reason: SlippageReason,
    /// Side that was checked.
    pub side: Side,
    /// Reference price as supplied, in scaled units.
    pub reference_scaled: u64,
    /// Fill price as supplied, in scaled units.
    pub fill_scaled: u64,
    /// Signed adverse slippage in bps, rounded away from zero. `None`
    /// when a price was zero.
    pub signed_slippage_bps: Option<i64>,
    /// Whole bps by which adverse slippage exceeded the cap (rounded up);
    /// `0` inside the cap.
    pub excess_bps: i64,
    /// Cap (bps) the fill was checked against.
    pub cap_bps: u32,
    /// Worst still-accepted scaled fill price, if computable.
    pub limit_scaled: Option<u64>,
}

impl ScaledSlippageDecision {
    /// Whether the fill was rejected outright.
    pub fn is_rejected(&self) -> bool {
        !self.accepted
    }
}

/// Checks scaled integer prices exactly, by cross-multiplication, so a
/// fill fractionally over the cap is rejected even though its whole-bps
/// figure might round down to the cap.
pub fn check_fill_scaled(
    config: &SlippageConfig,
    side: Side,
    reference_scaled: u64,
    fill_scaled: u64,
) -> ScaledSlippageDecision {
    let config = config.sanitized();
    let limit_scaled = limit_price_scaled(side, reference_scaled, config.max_slippage_bps);
    let base = ScaledSlippageDecision {
        accepted: !config.reject_invalid_input,
        verdict: SlippageVerdict::InvalidInput,
        reason: SlippageReason::InvalidReferencePrice,
        side,
        reference_scaled,
        fill_scaled,
        signed_slippage_bps: None,
        excess_bps: 0,
        cap_bps: config.max_slippage_bps,
        limit_scaled,
    };
    if reference_scaled == 0 {
        return base;
    }
    if fill_scaled == 0 {
        return ScaledSlippageDecision {
            reason: SlippageReason::InvalidFillPrice,
            ..base
        };
    }

    let signed_bps = signed_adverse_bps_scaled(side, reference_scaled, fill_scaled);
    // Exact comparisons: adverse_diff / reference  vs  bps / 10_000,
    // cross-multiplied in i128, which cannot overflow for u64 prices.
    let adverse_diff = match side {
        Side::Buy => i128::from(fill_scaled) - i128::from(reference_scaled),
        Side::Sell => i128::from(reference_scaled) - i128::from(fill_scaled),
    };
    let scaled_diff = adverse_diff * 10_000;
    let reference = i128::from(reference_scaled);
    let cap_limit = i128::from(config.max_slippage_bps) * reference;
    let warn_limit = i128::from(config.warn_slippage_bps) * reference;

    let (verdict, reason) = if scaled_diff > cap_limit {
        (SlippageVerdict::Rejected, SlippageReason::ExceedsCap)
    } else if config.reject_favourable_beyond_cap && scaled_diff < -cap_limit {
        (
            SlippageVerdict::Rejected,
            SlippageReason::FavourableBeyondCap,
        )
    } else if config.warn_slippage_bps != 0 && scaled_diff >= warn_limit {
        (SlippageVerdict::Warning, SlippageReason::NearCap)
    } else {
        (SlippageVerdict::Accepted, SlippageReason::WithinCap)
    };
    let excess_bps = signed_bps
        .map(|bps| {
            bps.saturating_sub(i64::from(config.max_slippage_bps))
                .max(0)
        })
        .unwrap_or(0);

    ScaledSlippageDecision {
        accepted: verdict != SlippageVerdict::Rejected,
        verdict,
        reason,
        signed_slippage_bps: signed_bps,
        excess_bps,
        ..base
    }
}

/// Stateful slippage guard that records every evaluated fill.
///
/// Gate fills on [`SlippageGuard::evaluate`] /
/// [`SlippageGuard::evaluate_attempt`]; use the `preview` variants to ask
/// without recording. Statistics cover recorded fills only.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SlippageGuard {
    /// Sanitized configuration in effect.
    pub config: SlippageConfig,
    /// Fills evaluated and recorded.
    pub evaluated_count: u64,
    /// Fills accepted below the warning band.
    pub accepted_count: u64,
    /// Fills accepted inside the warning band.
    pub warned_count: u64,
    /// Fills rejected for exceeding the cap (either direction in strict
    /// mode).
    pub rejected_count: u64,
    /// Fills whose input was malformed.
    pub invalid_count: u64,
    /// Sum of adverse slippage (bps) over valid recorded fills.
    pub total_adverse_bps: f64,
    /// Sum of signed slippage (bps) over valid recorded fills; favourable
    /// fills pull this down.
    pub total_signed_bps: f64,
    /// Worst adverse slippage (bps) seen on a valid recorded fill.
    pub max_adverse_bps: f64,
    /// Sum of adverse cost over valid recorded fills, saturating finite.
    pub total_adverse_cost: f64,
    /// Most recent recorded decision, if any.
    pub last_decision: Option<SlippageDecision>,
}

impl SlippageGuard {
    /// Creates a guard, clamping an invalid configuration into range.
    pub fn new(config: SlippageConfig) -> Self {
        Self {
            config: config.sanitized(),
            evaluated_count: 0,
            accepted_count: 0,
            warned_count: 0,
            rejected_count: 0,
            invalid_count: 0,
            total_adverse_bps: 0.0,
            total_signed_bps: 0.0,
            max_adverse_bps: 0.0,
            total_adverse_cost: 0.0,
            last_decision: None,
        }
    }

    /// Creates a guard, rejecting an invalid configuration.
    ///
    /// # Errors
    ///
    /// Returns the [`SlippageConfigError`] from [`SlippageConfig::validate`].
    pub fn try_new(config: SlippageConfig) -> Result<Self, SlippageConfigError> {
        config.validate()?;
        Ok(Self::new(config))
    }

    /// Checks a fill without recording it.
    pub fn preview(&self, side: Side, reference_price: f64, fill_price: f64) -> SlippageDecision {
        check_fill(&self.config, side, reference_price, fill_price)
    }

    /// Checks an attempt without recording it.
    pub fn preview_attempt(&self, attempt: &FillAttempt) -> SlippageDecision {
        check_attempt(&self.config, attempt)
    }

    /// Checks a fill, records the outcome, and returns the decision.
    pub fn evaluate(
        &mut self,
        side: Side,
        reference_price: f64,
        fill_price: f64,
    ) -> SlippageDecision {
        self.evaluate_attempt(&FillAttempt::new(side, reference_price, fill_price))
    }

    /// Checks an attempt, records the outcome, and returns the decision.
    pub fn evaluate_attempt(&mut self, attempt: &FillAttempt) -> SlippageDecision {
        let decision = check_attempt(&self.config, attempt);
        self.record(&decision);
        decision
    }

    /// Records an externally computed decision into the statistics.
    pub fn record(&mut self, decision: &SlippageDecision) {
        self.evaluated_count = self.evaluated_count.saturating_add(1);
        match decision.verdict {
            SlippageVerdict::Accepted => {
                self.accepted_count = self.accepted_count.saturating_add(1);
            }
            SlippageVerdict::Warning => {
                self.warned_count = self.warned_count.saturating_add(1);
            }
            SlippageVerdict::Rejected => {
                self.rejected_count = self.rejected_count.saturating_add(1);
            }
            SlippageVerdict::InvalidInput => {
                self.invalid_count = self.invalid_count.saturating_add(1);
            }
        }
        if decision.verdict != SlippageVerdict::InvalidInput {
            self.total_adverse_bps =
                saturate_bps(self.total_adverse_bps + decision.adverse_slippage_bps);
            self.total_signed_bps =
                saturate_bps(self.total_signed_bps + decision.signed_slippage_bps);
            if decision.adverse_slippage_bps > self.max_adverse_bps {
                self.max_adverse_bps = decision.adverse_slippage_bps;
            }
            let cost = self.total_adverse_cost + decision.adverse_cost;
            self.total_adverse_cost = if cost.is_finite() { cost } else { f64::MAX };
        }
        self.last_decision = Some(*decision);
    }

    /// Whether no fill has been recorded yet.
    pub fn is_empty(&self) -> bool {
        self.evaluated_count == 0
    }

    /// Number of recorded fills.
    pub fn len(&self) -> u64 {
        self.evaluated_count
    }

    /// Recorded fills that were accepted, warnings included. Invalid
    /// input accepted by configuration is not counted here.
    pub fn accepted_total(&self) -> u64 {
        self.accepted_count.saturating_add(self.warned_count)
    }

    /// Share of recorded fills rejected for slippage, in bps of the total
    /// (`0` when nothing has been recorded).
    pub fn rejection_rate_bps(&self) -> u32 {
        if self.evaluated_count == 0 {
            return 0;
        }
        let rate = u128::from(self.rejected_count) * 10_000 / u128::from(self.evaluated_count);
        u32::try_from(rate.min(10_000)).unwrap_or(10_000)
    }

    /// Mean adverse slippage (bps) over valid recorded fills, or `None`
    /// when there are none.
    pub fn average_adverse_bps(&self) -> Option<f64> {
        let valid = self.evaluated_count.saturating_sub(self.invalid_count);
        if valid == 0 {
            None
        } else {
            Some(self.total_adverse_bps / valid as f64)
        }
    }

    /// Mean signed slippage (bps) over valid recorded fills; negative
    /// means fills have been favourable on average. `None` when there are
    /// no valid recorded fills.
    pub fn average_signed_bps(&self) -> Option<f64> {
        let valid = self.evaluated_count.saturating_sub(self.invalid_count);
        if valid == 0 {
            None
        } else {
            Some(self.total_signed_bps / valid as f64)
        }
    }

    /// Changes the cap for future fills, clamping the warning band to fit.
    ///
    /// # Errors
    ///
    /// Returns [`SlippageConfigError::CapTooLarge`] above [`MAX_CAP_BPS`],
    /// leaving the configuration unchanged.
    pub fn set_cap_bps(&mut self, cap_bps: u32) -> Result<(), SlippageConfigError> {
        if cap_bps > MAX_CAP_BPS {
            return Err(SlippageConfigError::CapTooLarge);
        }
        self.config.max_slippage_bps = cap_bps;
        self.config = self.config.sanitized();
        Ok(())
    }

    /// Clears all statistics, keeping the configuration.
    pub fn reset(&mut self) {
        *self = Self::new(self.config);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_config() -> SlippageConfig {
        SlippageConfig {
            max_slippage_bps: 50,
            warn_slippage_bps: 25,
            reject_invalid_input: true,
            reject_favourable_beyond_cap: false,
        }
    }

    fn assert_close(actual: f64, expected: f64) {
        assert!(
            (actual - expected).abs() < 1e-6,
            "expected {expected}, got {actual}"
        );
    }

    #[test]
    fn buy_within_at_and_beyond_cap() {
        let config = test_config();
        let inside = check_fill(&config, Side::Buy, 100.0, 100.10);
        assert!(inside.accepted);
        assert_eq!(inside.verdict, SlippageVerdict::Accepted);
        assert_close(inside.adverse_slippage_bps, 10.0);
        assert_close(inside.excess_bps, 0.0);

        // Exactly at the 50 bps cap is accepted, with a warning.
        let at_cap = check_fill(&config, Side::Buy, 100.0, 100.50);
        assert!(at_cap.accepted);
        assert!(at_cap.is_warning());
        assert_close(at_cap.adverse_slippage_bps, 50.0);

        let beyond = check_fill(&config, Side::Buy, 100.0, 100.51);
        assert!(beyond.is_rejected());
        assert_eq!(beyond.reason, SlippageReason::ExceedsCap);
        assert_close(beyond.adverse_slippage_bps, 51.0);
        assert_close(beyond.excess_bps, 1.0);
        assert_close(beyond.limit_price.unwrap_or(0.0), 100.50);
    }

    #[test]
    fn sell_adverse_and_favourable_directions() {
        let config = test_config();
        // Selling below the reference is adverse.
        let adverse = check_fill(&config, Side::Sell, 100.0, 99.40);
        assert!(adverse.is_rejected());
        assert_close(adverse.signed_slippage_bps, 60.0);
        assert_close(adverse.limit_price.unwrap_or(0.0), 99.50);

        // Selling above the reference is favourable and always accepted
        // in the default (non-strict) mode, however large.
        let favourable = check_fill(&config, Side::Sell, 100.0, 105.0);
        assert!(favourable.accepted);
        assert_eq!(favourable.verdict, SlippageVerdict::Accepted);
        assert_close(favourable.signed_slippage_bps, -500.0);
        assert_close(favourable.adverse_slippage_bps, 0.0);
        assert_close(favourable.adverse_cost, 0.0);
    }

    #[test]
    fn warning_band_and_disabled_warning() {
        let config = test_config();
        let warned = check_fill(&config, Side::Buy, 200.0, 200.60);
        assert!(warned.accepted);
        assert_eq!(warned.verdict, SlippageVerdict::Warning);
        assert_eq!(warned.reason, SlippageReason::NearCap);
        assert_close(warned.adverse_slippage_bps, 30.0);

        let mut quiet = test_config();
        quiet.warn_slippage_bps = 0;
        let unwarned = check_fill(&quiet, Side::Buy, 200.0, 200.60);
        assert_eq!(unwarned.verdict, SlippageVerdict::Accepted);
    }

    #[test]
    fn strict_mode_rejects_implausibly_favourable_fill() {
        let mut strict = test_config();
        strict.reject_favourable_beyond_cap = true;
        let decision = check_fill(&strict, Side::Buy, 100.0, 99.0);
        assert!(decision.is_rejected());
        assert_eq!(decision.reason, SlippageReason::FavourableBeyondCap);
        // A modest improvement is still fine in strict mode.
        assert!(check_fill(&strict, Side::Buy, 100.0, 99.90).accepted);
    }

    #[test]
    fn invalid_prices_and_quantity_never_panic() {
        let config = test_config();
        for (reference, fill, reason) in [
            (0.0, 100.0, SlippageReason::InvalidReferencePrice),
            (-1.0, 100.0, SlippageReason::InvalidReferencePrice),
            (f64::NAN, 100.0, SlippageReason::InvalidReferencePrice),
            (100.0, 0.0, SlippageReason::InvalidFillPrice),
            (100.0, f64::INFINITY, SlippageReason::InvalidFillPrice),
            (100.0, f64::NAN, SlippageReason::InvalidFillPrice),
        ] {
            let decision = check_fill(&config, Side::Buy, reference, fill);
            assert!(decision.is_rejected());
            assert_eq!(decision.verdict, SlippageVerdict::InvalidInput);
            assert_eq!(decision.reason, reason);
        }

        let bad_quantity = FillAttempt::new(Side::Buy, 100.0, 100.0).with_quantity(0.0);
        let decision = check_attempt(&config, &bad_quantity);
        assert_eq!(decision.reason, SlippageReason::InvalidQuantity);
        assert!(decision.is_rejected());

        // With rejection of invalid input disabled, the fill is reported
        // as invalid but accepted.
        let mut lenient = test_config();
        lenient.reject_invalid_input = false;
        let decision = check_fill(&lenient, Side::Buy, 0.0, 100.0);
        assert!(decision.accepted);
        assert_eq!(decision.verdict, SlippageVerdict::InvalidInput);

        assert!(signed_adverse_bps(Side::Buy, 0.0, 1.0).is_none());
        assert!(adverse_bps(Side::Sell, 100.0, -1.0).is_none());
    }

    #[test]
    fn limit_price_range_and_bps_conversions() {
        assert_close(limit_price(Side::Buy, 100.0, 50).unwrap_or(0.0), 100.50);
        assert_close(limit_price(Side::Sell, 100.0, 50).unwrap_or(0.0), 99.50);
        // A cap of 100% or more floors the sell limit at zero.
        assert_close(limit_price(Side::Sell, 100.0, 20_000).unwrap_or(-1.0), 0.0);
        assert!(limit_price(Side::Buy, f64::NAN, 50).is_none());

        let (low, high) = acceptable_price_range(100.0, 50).unwrap_or((0.0, 0.0));
        assert_close(low, 99.50);
        assert_close(high, 100.50);
        assert!(acceptable_price_range(0.0, 50).is_none());

        assert_close(bps_to_fraction(50), 0.005);
        assert_eq!(fraction_to_bps(0.005), 50);
        assert_eq!(fraction_to_bps(-0.01), 0);
        assert_eq!(fraction_to_bps(f64::NAN), 0);
        assert_close(test_config().cap_fraction(), 0.005);
    }

    #[test]
    fn scaled_prices_are_exact_at_the_boundary() {
        let config = test_config();
        // 10,050 vs 10,000 is exactly 50 bps: accepted with a warning.
        let at_cap = check_fill_scaled(&config, Side::Buy, 10_000, 10_050);
        assert!(at_cap.accepted);
        assert_eq!(at_cap.verdict, SlippageVerdict::Warning);
        assert_eq!(at_cap.signed_slippage_bps, Some(50));
        assert_eq!(at_cap.limit_scaled, Some(10_050));

        let beyond = check_fill_scaled(&config, Side::Buy, 10_000, 10_051);
        assert!(beyond.is_rejected());
        assert_eq!(beyond.excess_bps, 1);

        // 335 vs 333 is about 60.06 bps: rejected, reported rounded up.
        let fractional = check_fill_scaled(&config, Side::Buy, 333, 335);
        assert!(fractional.is_rejected());
        assert_eq!(fractional.signed_slippage_bps, Some(61));

        // Sell side: filling below the reference is adverse.
        let sell = check_fill_scaled(&config, Side::Sell, 10_000, 9_940);
        assert!(sell.is_rejected());
        assert_eq!(sell.signed_slippage_bps, Some(60));
        assert_eq!(sell.limit_scaled, Some(9_950));

        // Favourable scaled fill reports negative bps, rounded away
        // from zero, and is accepted.
        let favourable = check_fill_scaled(&config, Side::Sell, 333, 335);
        assert!(favourable.accepted);
        assert_eq!(favourable.signed_slippage_bps, Some(-61));

        let invalid = check_fill_scaled(&config, Side::Buy, 0, 100);
        assert!(invalid.is_rejected());
        assert_eq!(invalid.reason, SlippageReason::InvalidReferencePrice);
        assert_eq!(invalid.signed_slippage_bps, None);
        assert!(signed_adverse_bps_scaled(Side::Buy, 100, 0).is_none());
        assert!(limit_price_scaled(Side::Buy, 0, 50).is_none());
    }

    #[test]
    fn guard_records_statistics_and_preview_does_not() {
        let mut guard = SlippageGuard::new(test_config());
        assert!(guard.is_empty());
        assert_eq!(guard.rejection_rate_bps(), 0);
        assert!(guard.average_adverse_bps().is_none());

        // Previewing a bad fill must not touch the statistics.
        assert!(guard.preview(Side::Buy, 100.0, 101.0).is_rejected());
        assert!(guard.is_empty());

        assert!(guard.evaluate(Side::Buy, 100.0, 100.10).accepted);
        assert!(guard.evaluate(Side::Buy, 100.0, 100.30).is_warning());
        assert!(guard.evaluate(Side::Buy, 100.0, 101.0).is_rejected());
        assert!(guard.evaluate(Side::Sell, 100.0, 101.0).accepted);
        let invalid = guard.evaluate(Side::Buy, 0.0, 100.0);
        assert_eq!(invalid.verdict, SlippageVerdict::InvalidInput);

        assert_eq!(guard.len(), 5);
        assert_eq!(guard.accepted_count, 2);
        assert_eq!(guard.warned_count, 1);
        assert_eq!(guard.rejected_count, 1);
        assert_eq!(guard.invalid_count, 1);
        assert_eq!(guard.accepted_total(), 3);
        assert_eq!(guard.rejection_rate_bps(), 2_000);
        assert_close(guard.max_adverse_bps, 100.0);
        // Valid fills: 10 + 30 + 100 + 0 adverse bps over 4 fills.
        assert_close(guard.average_adverse_bps().unwrap_or(-1.0), 35.0);
        // Signed: 10 + 30 + 100 - 100 = 40 over 4 fills.
        assert_close(guard.average_signed_bps().unwrap_or(-1.0), 10.0);
        assert!(guard.last_decision.is_some());

        guard.reset();
        assert!(guard.is_empty());
        assert_eq!(guard.config.max_slippage_bps, 50);
    }

    #[test]
    fn attempt_quantity_drives_adverse_cost() {
        let mut guard = SlippageGuard::new(test_config());
        let attempt = FillAttempt::new(Side::Buy, 100.0, 100.40).with_quantity(2.5);
        let decision = guard.evaluate_attempt(&attempt);
        assert!(decision.accepted);
        assert_close(decision.adverse_price_diff, 0.40);
        assert_close(decision.adverse_cost, 1.0);
        assert_close(guard.total_adverse_cost, 1.0);

        // A favourable fill has no adverse cost even at size.
        let attempt = FillAttempt::new(Side::Buy, 100.0, 99.0).with_quantity(10.0);
        let decision = guard.preview_attempt(&attempt);
        assert_close(decision.adverse_cost, 0.0);
    }

    #[test]
    fn config_validation_sanitizing_and_cap_update() {
        let mut bad = test_config();
        bad.max_slippage_bps = MAX_CAP_BPS + 1;
        assert_eq!(
            SlippageGuard::try_new(bad).unwrap_err(),
            SlippageConfigError::CapTooLarge
        );
        let guard = SlippageGuard::new(bad);
        assert_eq!(guard.config.max_slippage_bps, MAX_CAP_BPS);

        let mut warn_above = test_config();
        warn_above.warn_slippage_bps = 51;
        assert_eq!(
            warn_above.validate(),
            Err(SlippageConfigError::WarnAboveCap)
        );
        assert_eq!(warn_above.sanitized().warn_slippage_bps, 50);

        let mut guard = SlippageGuard::default();
        assert_eq!(guard.config.max_slippage_bps, 50);
        assert!(guard.set_cap_bps(10).is_ok());
        assert_eq!(guard.config.warn_slippage_bps, 10);
        assert!(guard.preview(Side::Buy, 100.0, 100.20).is_rejected());
        assert_eq!(
            guard.set_cap_bps(MAX_CAP_BPS + 1),
            Err(SlippageConfigError::CapTooLarge)
        );
        assert_eq!(guard.config.max_slippage_bps, 10);
    }

    #[test]
    fn extreme_ratios_saturate_instead_of_overflowing() {
        let config = test_config();
        let decision = check_fill(&config, Side::Buy, 1e-300, 1e300);
        assert!(decision.is_rejected());
        assert!(decision.adverse_slippage_bps.is_finite());
        assert_close(decision.adverse_slippage_bps, MAX_REPORTED_BPS);

        // Zero cap tolerates no adverse movement, but an exact fill and
        // a favourable fill still pass.
        let mut zero_cap = test_config();
        zero_cap.max_slippage_bps = 0;
        zero_cap.warn_slippage_bps = 0;
        assert!(check_fill(&zero_cap, Side::Buy, 100.0, 100.0).accepted);
        assert!(check_fill(&zero_cap, Side::Buy, 100.0, 99.0).accepted);
        assert!(check_fill(&zero_cap, Side::Buy, 100.0, 100.01).is_rejected());
        assert_eq!(Side::Buy.opposite(), Side::Sell);
        assert!(Side::Sell.is_sell());
    }
}
