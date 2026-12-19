//! Long-only guard for walk-forward backtests.
//!
//! The Step 4 strategy is long-only: flat or long, never short. A short
//! signal is a strategy/sign bug, not a trade to simulate, so it is
//! rejected loudly. Explicit `sanitize_*` helpers map shorts to flat
//! and count them, keeping degradation visible in reports. This guard
//! says nothing about profitability; it only enforces the constraint
//! under which out-of-sample results are measured.

use std::fmt;

/// Desired position produced by a strategy signal for one bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DesiredPosition {
    /// No position; exposure 0.
    Flat,
    /// Long position; exposure +1 (fully invested, unleveraged).
    Long,
    /// Short position; exposure -1. Always rejected by this guard.
    Short,
}

impl DesiredPosition {
    /// Signed exposure implied by this position: -1, 0, or +1.
    #[must_use]
    pub fn exposure(self) -> f64 {
        match self {
            Self::Flat => 0.0,
            Self::Long => 1.0,
            Self::Short => -1.0,
        }
    }

    /// Whether this position is short.
    #[must_use]
    pub fn is_short(self) -> bool {
        matches!(self, Self::Short)
    }

    /// Whether this position is allowed under the long-only rule.
    #[must_use]
    pub fn is_allowed(self) -> bool {
        !self.is_short()
    }

    /// Position implied by a signed exposure: positive `Long`,
    /// negative `Short`, zero `Flat`, non-finite `None`.
    #[must_use]
    pub fn from_exposure(exposure: f64) -> Option<Self> {
        if !exposure.is_finite() {
            None
        } else if exposure > 0.0 {
            Some(Self::Long)
        } else if exposure < 0.0 {
            Some(Self::Short)
        } else {
            Some(Self::Flat)
        }
    }
}

/// Why the long-only guard rejected an input.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum LongOnlyError {
    /// The strategy asked for a short position.
    ShortSignal,
    /// A signed exposure was negative.
    NegativeExposure {
        /// The offending exposure value.
        exposure: f64,
    },
    /// Exposure exceeded 1.0 (leveraged long), which the unleveraged
    /// long-only model does not simulate.
    LeveragedExposure {
        /// The offending exposure value.
        exposure: f64,
    },
    /// A value was `NaN` or infinite and cannot be classified.
    NonFinite,
    /// The first short signal in a sequence, with its bar index.
    ShortInSequence {
        /// Index of the first short signal in the checked slice.
        index: usize,
    },
}

impl fmt::Display for LongOnlyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ShortSignal => write!(f, "short signal rejected: long-only"),
            Self::NegativeExposure { exposure } => {
                write!(f, "negative exposure {exposure} rejected: long-only")
            }
            Self::LeveragedExposure { exposure } => {
                write!(f, "exposure {exposure} exceeds 1.0: leverage not modelled")
            }
            Self::NonFinite => write!(f, "non-finite value cannot be checked"),
            Self::ShortInSequence { index } => {
                write!(f, "short signal at bar index {index}: long-only")
            }
        }
    }
}

impl std::error::Error for LongOnlyError {}

/// Counters for a [`LongOnlyGuard`]; they belong in reports, since a
/// run that quietly flattened many shorts measures another strategy.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct GuardStats {
    /// Signals accepted as flat or long.
    pub accepted: usize,
    /// Short signals rejected with an error.
    pub rejected_short: usize,
    /// Short signals mapped to flat by a `sanitize_*` helper.
    pub sanitized_short: usize,
}

impl GuardStats {
    /// Total signals presented to the guard.
    #[must_use]
    pub fn total(&self) -> usize {
        self.accepted + self.rejected_short + self.sanitized_short
    }

    /// Whether any short signal was seen, rejected or sanitized.
    #[must_use]
    pub fn saw_short(&self) -> bool {
        self.rejected_short > 0 || self.sanitized_short > 0
    }
}

/// Stateful long-only guard that counts every decision it makes.
#[derive(Debug, Clone, Default)]
pub struct LongOnlyGuard {
    stats: GuardStats,
}

impl LongOnlyGuard {
    /// Create a guard with zeroed counters.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Counters accumulated so far.
    #[must_use]
    pub fn stats(&self) -> GuardStats {
        self.stats
    }

    /// Check one signal, rejecting shorts.
    ///
    /// # Errors
    /// Returns [`LongOnlyError::ShortSignal`] for `Short`.
    pub fn check(&mut self, signal: DesiredPosition) -> Result<DesiredPosition, LongOnlyError> {
        if signal.is_short() {
            self.stats.rejected_short += 1;
            Err(LongOnlyError::ShortSignal)
        } else {
            self.stats.accepted += 1;
            Ok(signal)
        }
    }

    /// Map a short signal to flat instead of erroring, counting it.
    ///
    /// Prefer [`Self::check`] so sign errors surface in development.
    pub fn sanitize(&mut self, signal: DesiredPosition) -> DesiredPosition {
        if signal.is_short() {
            self.stats.sanitized_short += 1;
            DesiredPosition::Flat
        } else {
            self.stats.accepted += 1;
            signal
        }
    }

    /// Check a signed exposure, which must lie in `[0.0, 1.0]`.
    ///
    /// # Errors
    /// Errors on negative, leveraged, or non-finite exposure.
    pub fn check_exposure(&mut self, exposure: f64) -> Result<f64, LongOnlyError> {
        let result = validate_exposure(exposure);
        match result {
            Ok(_) => self.stats.accepted += 1,
            Err(LongOnlyError::NegativeExposure { .. }) => self.stats.rejected_short += 1,
            Err(_) => {}
        }
        result
    }

    /// Clamp exposure into `[0.0, 1.0]`, counting negative inputs.
    /// Non-finite input sanitizes to `0.0` (flat), the only safe target.
    pub fn sanitize_exposure(&mut self, exposure: f64) -> f64 {
        if !exposure.is_finite() {
            0.0
        } else if exposure < 0.0 {
            self.stats.sanitized_short += 1;
            0.0
        } else {
            self.stats.accepted += 1;
            exposure.min(1.0)
        }
    }

    /// Check every signal, failing at the first short.
    ///
    /// Earlier signals count as accepted, the short as rejected, and
    /// later signals are not inspected.
    ///
    /// # Errors
    /// Returns [`LongOnlyError::ShortInSequence`] with the bar index.
    pub fn check_sequence(&mut self, signals: &[DesiredPosition]) -> Result<(), LongOnlyError> {
        for (index, signal) in signals.iter().enumerate() {
            if signal.is_short() {
                self.stats.rejected_short += 1;
                return Err(LongOnlyError::ShortInSequence { index });
            }
            self.stats.accepted += 1;
        }
        Ok(())
    }

    /// Sanitize a whole sequence, returning flat/long positions only.
    pub fn sanitize_sequence(&mut self, signals: &[DesiredPosition]) -> Vec<DesiredPosition> {
        signals.iter().map(|s| self.sanitize(*s)).collect()
    }
}

/// Stateless exposure validation: finite and within `[0.0, 1.0]`.
///
/// # Errors
/// Errors on negative, leveraged, or non-finite exposure.
pub fn validate_exposure(exposure: f64) -> Result<f64, LongOnlyError> {
    if !exposure.is_finite() {
        Err(LongOnlyError::NonFinite)
    } else if exposure < 0.0 {
        Err(LongOnlyError::NegativeExposure { exposure })
    } else if exposure > 1.0 {
        Err(LongOnlyError::LeveragedExposure { exposure })
    } else {
        Ok(exposure + 0.0) // normalize -0.0 to 0.0
    }
}

/// Count short signals in a sequence without mutating any guard.
#[must_use]
pub fn count_shorts(signals: &[DesiredPosition]) -> usize {
    signals.iter().filter(|s| s.is_short()).count()
}

/// Whether a transition stays inside the long-only set. Any transition
/// touching `Short` is disallowed: the model never opens one.
#[must_use]
pub fn transition_allowed(from: DesiredPosition, to: DesiredPosition) -> bool {
    from.is_allowed() && to.is_allowed()
}

#[cfg(test)]
mod tests {
    use super::*;
    use DesiredPosition::{Flat, Long, Short};

    const EPS: f64 = 1e-12;

    #[test]
    fn flat_and_long_are_accepted() {
        let mut guard = LongOnlyGuard::new();
        assert_eq!(guard.check(Flat), Ok(Flat));
        assert_eq!(guard.check(Long), Ok(Long));
        assert_eq!(guard.stats().accepted, 2);
        assert!(!guard.stats().saw_short());
    }

    #[test]
    fn short_signal_is_rejected_and_counted() {
        let mut guard = LongOnlyGuard::new();
        assert_eq!(guard.check(Short), Err(LongOnlyError::ShortSignal));
        assert_eq!(guard.stats().rejected_short, 1);
        assert!(guard.stats().saw_short());
        assert_eq!(guard.stats().total(), 1);
    }

    #[test]
    fn sanitize_maps_short_to_flat() {
        let mut guard = LongOnlyGuard::new();
        assert_eq!(guard.sanitize(Short), Flat);
        assert_eq!(guard.sanitize(Long), Long);
        assert_eq!(guard.stats().sanitized_short, 1);
        assert_eq!(guard.stats().accepted, 1);
    }

    #[test]
    fn exposure_bounds_are_enforced() {
        let mut guard = LongOnlyGuard::new();
        assert!((guard.check_exposure(0.0).expect("zero") - 0.0).abs() < EPS);
        assert!((guard.check_exposure(1.0).expect("one") - 1.0).abs() < EPS);
        assert!(matches!(
            guard.check_exposure(-0.5),
            Err(LongOnlyError::NegativeExposure { .. })
        ));
        assert!(matches!(
            guard.check_exposure(1.5),
            Err(LongOnlyError::LeveragedExposure { .. })
        ));
        assert_eq!(
            guard.check_exposure(f64::NAN),
            Err(LongOnlyError::NonFinite)
        );
        assert_eq!(guard.stats().rejected_short, 1);
    }

    #[test]
    fn sanitize_exposure_clamps_and_flattens_non_finite() {
        let mut guard = LongOnlyGuard::new();
        assert!((guard.sanitize_exposure(-2.0) - 0.0).abs() < EPS);
        assert!((guard.sanitize_exposure(0.25) - 0.25).abs() < EPS);
        assert!((guard.sanitize_exposure(3.0) - 1.0).abs() < EPS);
        assert!((guard.sanitize_exposure(f64::INFINITY) - 0.0).abs() < EPS);
        assert_eq!(guard.stats().sanitized_short, 1);
    }

    #[test]
    fn sequence_check_reports_first_short_index() {
        let signals = [Long, Flat, Short, Short];
        let mut guard = LongOnlyGuard::new();
        assert_eq!(
            guard.check_sequence(&signals),
            Err(LongOnlyError::ShortInSequence { index: 2 })
        );
        assert_eq!(guard.stats().accepted, 2);
        assert_eq!(count_shorts(&signals), 2);
        assert_eq!(guard.check_sequence(&[Flat, Long]), Ok(()));
        assert_eq!(guard.sanitize_sequence(&[Short, Long]), vec![Flat, Long]);
    }

    #[test]
    fn exposure_classification_and_transitions() {
        assert!((Long.exposure() - 1.0).abs() < EPS);
        assert!((Short.exposure() + 1.0).abs() < EPS);
        assert_eq!(DesiredPosition::from_exposure(-0.1), Some(Short));
        assert_eq!(DesiredPosition::from_exposure(-0.0), Some(Flat));
        assert_eq!(DesiredPosition::from_exposure(f64::NAN), None);
        assert!(Long.is_allowed() && !Short.is_allowed());
        assert!(transition_allowed(Flat, Long));
        assert!(transition_allowed(Long, Flat));
        assert!(!transition_allowed(Flat, Short));
        assert!(!transition_allowed(Short, Flat));
    }
}
