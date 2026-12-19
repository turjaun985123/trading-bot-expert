//! Leverage cap checks for the market-agnostic risk engine.
//!
//! A leverage cap bounds how much exposure may be taken relative to account
//! equity: `leverage = notional / equity`. This module validates a requested
//! leverage (or a notional/equity pair) against a configured maximum,
//! reports headroom and utilisation, can clamp a request down to the cap,
//! and can summarise a batch of requests. It is pure arithmetic: no network
//! access, no credentials, and no venue-specific assumptions. For spot
//! trading the natural cap is `1.0`; higher caps only become relevant if a
//! future, separately approved margin product is added.

use std::fmt;

/// Default fraction of the cap at which a request is flagged as a warning.
pub const DEFAULT_WARNING_FRACTION: f64 = 0.8;

/// Errors returned by leverage cap validation and checks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LeverageCapError {
    /// The configured maximum leverage was not finite and positive.
    InvalidMaxLeverage,
    /// The warning fraction was not finite and within `(0.0, 1.0]`.
    InvalidWarningFraction,
    /// The requested leverage was not finite and non-negative.
    InvalidRequestedLeverage,
    /// The notional value was not finite and non-negative.
    InvalidNotional,
    /// The equity value was not finite and positive.
    InvalidEquity,
    /// A computed value overflowed to a non-finite result.
    Overflow,
}

impl fmt::Display for LeverageCapError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let message = match self {
            Self::InvalidMaxLeverage => "maximum leverage must be finite and positive",
            Self::InvalidWarningFraction => "warning fraction must be finite and within (0.0, 1.0]",
            Self::InvalidRequestedLeverage => "requested leverage must be finite and non-negative",
            Self::InvalidNotional => "notional must be finite and non-negative",
            Self::InvalidEquity => "equity must be finite and positive",
            Self::Overflow => "leverage calculation overflowed",
        };
        f.write_str(message)
    }
}

impl std::error::Error for LeverageCapError {}

/// Outcome of a leverage cap check.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LeverageCapVerdict {
    /// The request is within the cap and below the warning threshold.
    Allowed,
    /// The request is within the cap but at or above the warning threshold.
    Warning,
    /// The request exceeds the cap and must not proceed as requested.
    Rejected,
}

impl LeverageCapVerdict {
    /// Returns `true` when the request may proceed (allowed or warning).
    pub fn is_permitted(self) -> bool {
        matches!(self, Self::Allowed | Self::Warning)
    }
}

/// Full result of checking one leverage request against a cap.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LeverageAssessment {
    /// Leverage that was requested (or derived from notional and equity).
    pub requested_leverage: f64,
    /// Maximum leverage permitted by the cap.
    pub max_leverage: f64,
    /// Requested leverage clamped down to the cap.
    pub effective_leverage: f64,
    /// Unused leverage below the cap; zero when the request is rejected.
    pub headroom: f64,
    /// Amount by which the request exceeds the cap; zero when permitted.
    pub excess: f64,
    /// Requested leverage as a fraction of the cap (`1.0` means at cap).
    pub utilization: f64,
    /// Whether the request is allowed, a warning, or rejected.
    pub verdict: LeverageCapVerdict,
}

/// A validated leverage cap with a warning threshold.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LeverageCap {
    /// Maximum permitted leverage, finite and positive.
    pub max_leverage: f64,
    /// Fraction of the cap at which warnings start, within `(0.0, 1.0]`.
    pub warning_fraction: f64,
}

impl LeverageCap {
    /// Creates a cap with the default warning fraction.
    ///
    /// # Errors
    ///
    /// Returns [`LeverageCapError::InvalidMaxLeverage`] when `max_leverage`
    /// is not finite and positive.
    pub fn new(max_leverage: f64) -> Result<Self, LeverageCapError> {
        Self::with_warning_fraction(max_leverage, DEFAULT_WARNING_FRACTION)
    }

    /// Creates a cap with an explicit warning fraction.
    ///
    /// # Errors
    ///
    /// Returns an error when `max_leverage` is not finite and positive, or
    /// when `warning_fraction` is not finite and within `(0.0, 1.0]`.
    pub fn with_warning_fraction(
        max_leverage: f64,
        warning_fraction: f64,
    ) -> Result<Self, LeverageCapError> {
        if !max_leverage.is_finite() || max_leverage <= 0.0 {
            return Err(LeverageCapError::InvalidMaxLeverage);
        }
        if !warning_fraction.is_finite() || warning_fraction <= 0.0 || warning_fraction > 1.0 {
            return Err(LeverageCapError::InvalidWarningFraction);
        }
        Ok(Self {
            max_leverage,
            warning_fraction,
        })
    }

    /// Returns the stricter (smaller) of two caps, keeping this cap's
    /// warning fraction. Useful when account-level and strategy-level caps
    /// must both hold.
    pub fn stricter_of(self, other: Self) -> Self {
        Self {
            max_leverage: self.max_leverage.min(other.max_leverage),
            warning_fraction: self.warning_fraction,
        }
    }

    /// Checks a requested leverage against this cap.
    ///
    /// # Errors
    ///
    /// Returns [`LeverageCapError::InvalidRequestedLeverage`] when the
    /// request is not finite and non-negative, or
    /// [`LeverageCapError::Overflow`] when utilisation is non-finite.
    pub fn check_leverage(
        self,
        requested_leverage: f64,
    ) -> Result<LeverageAssessment, LeverageCapError> {
        if !requested_leverage.is_finite() || requested_leverage < 0.0 {
            return Err(LeverageCapError::InvalidRequestedLeverage);
        }
        let utilization = requested_leverage / self.max_leverage;
        if !utilization.is_finite() {
            return Err(LeverageCapError::Overflow);
        }
        let verdict = if requested_leverage > self.max_leverage {
            LeverageCapVerdict::Rejected
        } else if utilization >= self.warning_fraction {
            LeverageCapVerdict::Warning
        } else {
            LeverageCapVerdict::Allowed
        };
        Ok(LeverageAssessment {
            requested_leverage,
            max_leverage: self.max_leverage,
            effective_leverage: requested_leverage.min(self.max_leverage),
            headroom: (self.max_leverage - requested_leverage).max(0.0),
            excess: (requested_leverage - self.max_leverage).max(0.0),
            utilization,
            verdict,
        })
    }

    /// Checks a position described by notional value and account equity.
    ///
    /// The implied leverage is `notional / equity`.
    ///
    /// # Errors
    ///
    /// Returns an error for an invalid notional or equity, or when the
    /// implied leverage overflows.
    pub fn check_position(
        self,
        notional: f64,
        equity: f64,
    ) -> Result<LeverageAssessment, LeverageCapError> {
        let leverage = implied_leverage(notional, equity)?;
        self.check_leverage(leverage)
    }

    /// Returns `true` when the requested leverage is within the cap.
    /// Invalid requests return `false` rather than panicking.
    pub fn is_within_cap(self, requested_leverage: f64) -> bool {
        requested_leverage.is_finite()
            && requested_leverage >= 0.0
            && requested_leverage <= self.max_leverage
    }

    /// Clamps a requested leverage down to the cap.
    ///
    /// # Errors
    ///
    /// Returns [`LeverageCapError::InvalidRequestedLeverage`] when the
    /// request is not finite and non-negative.
    pub fn clamp_leverage(self, requested_leverage: f64) -> Result<f64, LeverageCapError> {
        if !requested_leverage.is_finite() || requested_leverage < 0.0 {
            return Err(LeverageCapError::InvalidRequestedLeverage);
        }
        Ok(requested_leverage.min(self.max_leverage))
    }

    /// Largest notional permitted for the given equity under this cap.
    ///
    /// # Errors
    ///
    /// Returns an error for invalid equity or on overflow.
    pub fn max_notional(self, equity: f64) -> Result<f64, LeverageCapError> {
        validate_equity(equity)?;
        let notional = equity * self.max_leverage;
        if notional.is_finite() {
            Ok(notional)
        } else {
            Err(LeverageCapError::Overflow)
        }
    }

    /// Additional notional that may still be added on top of
    /// `current_notional` without breaching the cap. Zero when the current
    /// position already meets or exceeds the cap.
    ///
    /// # Errors
    ///
    /// Returns an error for invalid inputs or on overflow.
    pub fn remaining_notional_capacity(
        self,
        current_notional: f64,
        equity: f64,
    ) -> Result<f64, LeverageCapError> {
        validate_notional(current_notional)?;
        let limit = self.max_notional(equity)?;
        Ok((limit - current_notional).max(0.0))
    }

    /// Checks each requested leverage in `requests`, preserving order.
    /// An empty slice yields an empty vector.
    pub fn check_many(self, requests: &[f64]) -> Vec<Result<LeverageAssessment, LeverageCapError>> {
        requests
            .iter()
            .map(|&request| self.check_leverage(request))
            .collect()
    }

    /// Summarises a batch of requested leverages against this cap.
    /// An empty slice yields an all-zero summary with no maximum.
    pub fn summarize(self, requests: &[f64]) -> LeverageCapSummary {
        let mut summary = LeverageCapSummary {
            total: requests.len(),
            allowed: 0,
            warning: 0,
            rejected: 0,
            invalid: 0,
            max_requested: None,
        };
        for &request in requests {
            match self.check_leverage(request) {
                Ok(assessment) => {
                    match assessment.verdict {
                        LeverageCapVerdict::Allowed => summary.allowed += 1,
                        LeverageCapVerdict::Warning => summary.warning += 1,
                        LeverageCapVerdict::Rejected => summary.rejected += 1,
                    }
                    summary.max_requested = Some(match summary.max_requested {
                        Some(current) => current.max(request),
                        None => request,
                    });
                }
                Err(_) => summary.invalid += 1,
            }
        }
        summary
    }
}

/// Aggregate counts from checking a batch of leverage requests.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LeverageCapSummary {
    /// Total number of requests examined.
    pub total: usize,
    /// Requests allowed without a warning.
    pub allowed: usize,
    /// Requests permitted but at or above the warning threshold.
    pub warning: usize,
    /// Requests rejected for exceeding the cap.
    pub rejected: usize,
    /// Requests that were not valid leverage values.
    pub invalid: usize,
    /// Largest valid requested leverage, or `None` if there were none.
    pub max_requested: Option<f64>,
}

/// Computes implied leverage as `notional / equity`.
///
/// # Errors
///
/// Returns an error for an invalid notional or equity, or on overflow.
pub fn implied_leverage(notional: f64, equity: f64) -> Result<f64, LeverageCapError> {
    validate_notional(notional)?;
    validate_equity(equity)?;
    let leverage = notional / equity;
    if leverage.is_finite() {
        Ok(leverage)
    } else {
        Err(LeverageCapError::Overflow)
    }
}

/// Validates a notional value: finite and non-negative.
pub fn validate_notional(notional: f64) -> Result<(), LeverageCapError> {
    if notional.is_finite() && notional >= 0.0 {
        Ok(())
    } else {
        Err(LeverageCapError::InvalidNotional)
    }
}

/// Validates an equity value: finite and positive.
pub fn validate_equity(equity: f64) -> Result<(), LeverageCapError> {
    if equity.is_finite() && equity > 0.0 {
        Ok(())
    } else {
        Err(LeverageCapError::InvalidEquity)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_close(actual: f64, expected: f64) {
        assert!(
            (actual - expected).abs() < 1e-9,
            "expected {expected}, got {actual}"
        );
    }

    #[test]
    fn allows_warns_and_rejects_by_threshold() {
        let cap = LeverageCap::new(2.0).expect("valid cap");

        let allowed = cap.check_leverage(1.0).expect("valid request");
        assert_eq!(allowed.verdict, LeverageCapVerdict::Allowed);
        assert!(allowed.verdict.is_permitted());
        assert_close(allowed.headroom, 1.0);
        assert_close(allowed.excess, 0.0);
        assert_close(allowed.utilization, 0.5);

        // 1.7 / 2.0 = 0.85 utilisation, above the 0.8 warning fraction.
        let warning = cap.check_leverage(1.7).expect("valid request");
        assert_eq!(warning.verdict, LeverageCapVerdict::Warning);
        assert!(warning.verdict.is_permitted());

        let rejected = cap.check_leverage(2.5).expect("valid request");
        assert_eq!(rejected.verdict, LeverageCapVerdict::Rejected);
        assert!(!rejected.verdict.is_permitted());
        assert_close(rejected.effective_leverage, 2.0);
        assert_close(rejected.headroom, 0.0);
        assert_close(rejected.excess, 0.5);
    }

    #[test]
    fn spot_cap_of_one_rejects_any_leverage_above_one() {
        let cap = LeverageCap::new(1.0).expect("valid cap");
        assert!(cap.is_within_cap(1.0));
        assert!(cap.is_within_cap(0.0));
        assert!(!cap.is_within_cap(1.01));
        assert!(!cap.is_within_cap(f64::NAN));

        let assessment = cap.check_position(1_500.0, 1_000.0).expect("valid");
        assert_eq!(assessment.verdict, LeverageCapVerdict::Rejected);
        assert_close(assessment.requested_leverage, 1.5);
    }

    #[test]
    fn notional_capacity_and_clamping() {
        let cap = LeverageCap::new(3.0).expect("valid cap");
        assert_close(cap.max_notional(1_000.0).expect("valid"), 3_000.0);
        assert_close(
            cap.remaining_notional_capacity(1_200.0, 1_000.0)
                .expect("valid"),
            1_800.0,
        );
        // Already over the cap: no remaining capacity, never negative.
        assert_close(
            cap.remaining_notional_capacity(4_000.0, 1_000.0)
                .expect("valid"),
            0.0,
        );
        assert_close(cap.clamp_leverage(5.0).expect("valid"), 3.0);
        assert_close(cap.clamp_leverage(1.25).expect("valid"), 1.25);
        assert_close(implied_leverage(500.0, 1_000.0).expect("valid"), 0.5);
    }

    #[test]
    fn invalid_inputs_are_errors_not_panics() {
        assert_eq!(
            LeverageCap::new(0.0),
            Err(LeverageCapError::InvalidMaxLeverage)
        );
        assert_eq!(
            LeverageCap::new(f64::INFINITY),
            Err(LeverageCapError::InvalidMaxLeverage)
        );
        assert_eq!(
            LeverageCap::with_warning_fraction(2.0, 0.0),
            Err(LeverageCapError::InvalidWarningFraction)
        );
        assert_eq!(
            LeverageCap::with_warning_fraction(2.0, 1.5),
            Err(LeverageCapError::InvalidWarningFraction)
        );

        let cap = LeverageCap::new(2.0).expect("valid cap");
        assert_eq!(
            cap.check_leverage(-1.0),
            Err(LeverageCapError::InvalidRequestedLeverage)
        );
        assert_eq!(
            cap.check_leverage(f64::NAN),
            Err(LeverageCapError::InvalidRequestedLeverage)
        );
        assert_eq!(
            cap.check_position(100.0, 0.0),
            Err(LeverageCapError::InvalidEquity)
        );
        assert_eq!(
            cap.check_position(-100.0, 1_000.0),
            Err(LeverageCapError::InvalidNotional)
        );
        assert_eq!(cap.max_notional(f64::MAX), Err(LeverageCapError::Overflow));
    }

    #[test]
    fn stricter_of_and_batch_summary_handle_empty_input() {
        let account = LeverageCap::new(5.0).expect("valid cap");
        let strategy = LeverageCap::new(2.0).expect("valid cap");
        assert_close(account.stricter_of(strategy).max_leverage, 2.0);
        assert_close(strategy.stricter_of(account).max_leverage, 2.0);

        let cap = LeverageCap::new(2.0).expect("valid cap");
        let empty = cap.summarize(&[]);
        assert_eq!(empty.total, 0);
        assert_eq!(empty.max_requested, None);
        assert!(cap.check_many(&[]).is_empty());

        let summary = cap.summarize(&[0.5, 1.8, 3.0, -1.0]);
        assert_eq!(summary.total, 4);
        assert_eq!(summary.allowed, 1);
        assert_eq!(summary.warning, 1);
        assert_eq!(summary.rejected, 1);
        assert_eq!(summary.invalid, 1);
        assert_close(summary.max_requested.expect("has valid request"), 3.0);
    }
}
