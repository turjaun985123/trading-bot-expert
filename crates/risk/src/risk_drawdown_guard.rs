//! Max-drawdown guard for account equity.
//!
//! The guard tracks the highest observed equity (the peak) and compares the
//! latest equity against it. Drawdown is expressed as a fraction of the peak:
//! a fall from 1,000 to 800 is a drawdown fraction of `0.20` (20%).
//!
//! Once the configured maximum drawdown is reached, the breach is latched:
//! trading stays blocked even if equity later recovers, until the operator
//! explicitly resets or rebases the guard. This is deliberate — a drawdown
//! breach is a stop-and-review event, not something to trade through.
//!
//! The module is market-agnostic and standalone: it only consumes equity
//! numbers supplied by the caller. It makes no network calls and holds no
//! credentials. It also makes no claim that any threshold prevents losses;
//! it only enforces the limit it is configured with.

use std::fmt;

/// Errors returned when configuring or feeding the drawdown guard.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DrawdownError {
    /// Maximum drawdown fraction was not finite or not in `(0.0, 1.0]`.
    InvalidMaxDrawdown,
    /// Warning fraction was not finite, negative, or not below the maximum.
    InvalidWarningFraction,
    /// Minimum peak equity was negative or not finite.
    InvalidMinPeakEquity,
    /// An equity observation was negative or not finite.
    InvalidEquity,
    /// A drawdown fraction passed to a helper was outside `[0.0, 1.0)`.
    InvalidDrawdownFraction,
}

impl fmt::Display for DrawdownError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let message = match self {
            DrawdownError::InvalidMaxDrawdown => {
                "max drawdown fraction must be finite and in (0.0, 1.0]"
            }
            DrawdownError::InvalidWarningFraction => {
                "warning fraction must be finite, non-negative, and below the maximum"
            }
            DrawdownError::InvalidMinPeakEquity => {
                "minimum peak equity must be finite and non-negative"
            }
            DrawdownError::InvalidEquity => "equity must be finite and non-negative",
            DrawdownError::InvalidDrawdownFraction => {
                "drawdown fraction must be finite and in [0.0, 1.0)"
            }
        };
        f.write_str(message)
    }
}

impl std::error::Error for DrawdownError {}

/// Configuration for [`DrawdownGuard`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DrawdownConfig {
    /// Breach threshold as a fraction of peak equity, in `(0.0, 1.0]`.
    /// For example `0.20` blocks trading after a 20% fall from the peak.
    pub max_drawdown_fraction: f64,
    /// Early-warning threshold as a fraction of peak equity. Must be
    /// non-negative and below `max_drawdown_fraction`. `0.0` disables the
    /// warning state in practice only when drawdown is exactly zero; any
    /// positive drawdown then reports [`DrawdownStatus::Warning`].
    pub warning_fraction: f64,
    /// Peaks at or below this equity are not enforced, so tiny or freshly
    /// funded accounts do not breach on noise. `0.0` enforces any peak.
    pub min_peak_equity: f64,
}

impl Default for DrawdownConfig {
    fn default() -> Self {
        DrawdownConfig {
            max_drawdown_fraction: 0.20,
            warning_fraction: 0.15,
            min_peak_equity: 0.0,
        }
    }
}

impl DrawdownConfig {
    /// Creates a validated configuration.
    pub fn new(
        max_drawdown_fraction: f64,
        warning_fraction: f64,
        min_peak_equity: f64,
    ) -> Result<Self, DrawdownError> {
        let config = DrawdownConfig {
            max_drawdown_fraction,
            warning_fraction,
            min_peak_equity,
        };
        config.validate()?;
        Ok(config)
    }

    /// Checks that every field is finite and in range.
    pub fn validate(&self) -> Result<(), DrawdownError> {
        if !self.max_drawdown_fraction.is_finite()
            || self.max_drawdown_fraction <= 0.0
            || self.max_drawdown_fraction > 1.0
        {
            return Err(DrawdownError::InvalidMaxDrawdown);
        }
        if !self.warning_fraction.is_finite()
            || self.warning_fraction < 0.0
            || self.warning_fraction >= self.max_drawdown_fraction
        {
            return Err(DrawdownError::InvalidWarningFraction);
        }
        if !self.min_peak_equity.is_finite() || self.min_peak_equity < 0.0 {
            return Err(DrawdownError::InvalidMinPeakEquity);
        }
        Ok(())
    }

    /// Equity level at which a breach triggers for the given peak.
    ///
    /// Returns `None` for a negative or non-finite peak.
    pub fn breach_floor_equity(&self, peak_equity: f64) -> Option<f64> {
        if validate_equity(peak_equity).is_err() || self.validate().is_err() {
            return None;
        }
        Some(peak_equity * (1.0 - self.max_drawdown_fraction))
    }
}

/// Health of the account relative to the configured drawdown limits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DrawdownStatus {
    /// No usable peak yet (no observations, or peak not above the minimum).
    InsufficientData,
    /// Drawdown is below the warning threshold.
    Ok,
    /// Drawdown reached the warning threshold but not the maximum.
    Warning,
    /// Drawdown reached the maximum, or a previous breach is latched.
    Breached,
}

impl DrawdownStatus {
    /// Whether new risk may be taken in this state.
    ///
    /// `InsufficientData` does not block: there is no peak to protect yet.
    /// Callers that prefer fail-closed behaviour should check for it.
    pub fn allows_trading(&self) -> bool {
        !matches!(self, DrawdownStatus::Breached)
    }
}

/// Point-in-time view of the guard after an observation.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DrawdownSnapshot {
    /// Highest equity observed since the last reset or rebase.
    pub peak_equity: f64,
    /// Most recent equity observed.
    pub current_equity: f64,
    /// `peak_equity - current_equity`, never negative.
    pub drawdown_amount: f64,
    /// Drawdown as a fraction of the peak, in `[0.0, 1.0]`.
    pub drawdown_fraction: f64,
    /// Remaining drawdown room before breach, as a fraction of the peak.
    /// Zero once breached.
    pub headroom_fraction: f64,
    /// Equity level at which a breach triggers for the current peak.
    pub breach_floor_equity: f64,
    /// Classified state, including any latched breach.
    pub status: DrawdownStatus,
    /// Number of observations accepted since the last reset.
    pub observations: u64,
}

/// Stateful max-drawdown guard with a latched breach.
///
/// Fields are public for inspection and serialisation by callers; mutating
/// them directly can create inconsistent state, which the methods tolerate
/// by re-validating the configuration and treating missing values as
/// insufficient data rather than panicking.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct DrawdownGuard {
    /// Limits enforced by this guard.
    pub config: DrawdownConfig,
    /// Highest equity observed since the last reset or rebase.
    pub peak_equity: Option<f64>,
    /// Most recent equity observed.
    pub current_equity: Option<f64>,
    /// Observations accepted since the last reset.
    pub observations: u64,
    /// Number of transitions into the breached state since creation or the
    /// last full reset. Staying breached does not increment this.
    pub breach_count: u64,
    /// Deepest drawdown fraction observed since the last reset or rebase.
    pub max_observed_drawdown_fraction: f64,
    /// True once a breach has occurred, until reset or rebase.
    pub latched_breach: bool,
    /// Whether the previous observation was already breached, used to count
    /// breach transitions rather than breached observations.
    pub was_breached: bool,
}

impl DrawdownGuard {
    /// Creates a guard enforcing `config`.
    pub fn new(config: DrawdownConfig) -> Result<Self, DrawdownError> {
        config.validate()?;
        Ok(DrawdownGuard {
            config,
            ..DrawdownGuard::default()
        })
    }

    /// Records an equity observation and returns the resulting snapshot.
    ///
    /// Rejects negative or non-finite equity without changing state.
    pub fn observe(&mut self, equity: f64) -> Result<DrawdownSnapshot, DrawdownError> {
        self.config.validate()?;
        validate_equity(equity)?;

        let peak = match self.peak_equity {
            Some(previous) if previous.is_finite() && previous > equity => previous,
            _ => equity,
        };
        self.peak_equity = Some(peak);
        self.current_equity = Some(equity);
        self.observations = self.observations.saturating_add(1);

        let fraction = drawdown_fraction(peak, equity).unwrap_or(0.0);
        if fraction > self.max_observed_drawdown_fraction
            || !self.max_observed_drawdown_fraction.is_finite()
        {
            self.max_observed_drawdown_fraction = fraction;
        }

        let breached_now = self.is_enforced(peak) && fraction >= self.config.max_drawdown_fraction;
        if breached_now && !self.was_breached {
            self.breach_count = self.breach_count.saturating_add(1);
        }
        if breached_now {
            self.latched_breach = true;
        }
        self.was_breached = breached_now;

        match self.snapshot() {
            Some(snapshot) => Ok(snapshot),
            None => Err(DrawdownError::InvalidEquity),
        }
    }

    /// Current snapshot, or `None` before the first observation (or if the
    /// public fields were mutated into an inconsistent state).
    pub fn snapshot(&self) -> Option<DrawdownSnapshot> {
        let peak = self.peak_equity?;
        let current = self.current_equity?;
        if validate_equity(peak).is_err() || validate_equity(current).is_err() {
            return None;
        }
        let fraction = drawdown_fraction(peak, current)?;
        let status = if self.latched_breach {
            DrawdownStatus::Breached
        } else {
            classify_drawdown(&self.config, peak, fraction)
        };
        let headroom = if status == DrawdownStatus::Breached {
            0.0
        } else {
            (self.config.max_drawdown_fraction - fraction).clamp(0.0, 1.0)
        };
        Some(DrawdownSnapshot {
            peak_equity: peak,
            current_equity: current,
            drawdown_amount: (peak - current).max(0.0),
            drawdown_fraction: fraction,
            headroom_fraction: headroom,
            breach_floor_equity: self.config.breach_floor_equity(peak).unwrap_or(peak),
            status,
            observations: self.observations,
        })
    }

    /// Current status; [`DrawdownStatus::InsufficientData`] before any
    /// observation, [`DrawdownStatus::Breached`] while a breach is latched.
    pub fn status(&self) -> DrawdownStatus {
        if self.latched_breach {
            return DrawdownStatus::Breached;
        }
        match self.snapshot() {
            Some(snapshot) => snapshot.status,
            None => DrawdownStatus::InsufficientData,
        }
    }

    /// Whether new risk may be taken right now.
    pub fn allows_trading(&self) -> bool {
        self.status().allows_trading()
    }

    /// Whether a breach is currently latched.
    pub fn is_breached(&self) -> bool {
        self.status() == DrawdownStatus::Breached
    }

    /// Whether drawdown limits are enforced for this peak, i.e. the peak is
    /// strictly above the configured minimum.
    pub fn is_enforced(&self, peak_equity: f64) -> bool {
        peak_equity.is_finite() && peak_equity > self.config.min_peak_equity && peak_equity > 0.0
    }

    /// Gain, as a fraction of current equity, needed to return to the peak.
    ///
    /// For example at a 20% drawdown this is `0.25`: recovering from 800 to
    /// 1,000 requires a 25% gain. `None` before any observation or when
    /// current equity is zero (recovery from zero is undefined).
    pub fn recovery_gain_fraction(&self) -> Option<f64> {
        let snapshot = self.snapshot()?;
        recovery_gain_fraction(snapshot.drawdown_fraction)
    }

    /// Clears all state, including the latched breach and breach count.
    /// The configuration is kept.
    pub fn reset(&mut self) {
        let config = self.config;
        *self = DrawdownGuard {
            config,
            ..DrawdownGuard::default()
        };
    }

    /// Restarts tracking from `equity` as both peak and current equity,
    /// clearing any latched breach. The breach count is preserved as an
    /// audit trail. Use after an operator review of a breach.
    pub fn rebase(&mut self, equity: f64) -> Result<DrawdownSnapshot, DrawdownError> {
        self.config.validate()?;
        validate_equity(equity)?;
        let breach_count = self.breach_count;
        let config = self.config;
        *self = DrawdownGuard {
            config,
            breach_count,
            ..DrawdownGuard::default()
        };
        self.observe(equity)
    }
}

/// Validates a single equity value: finite and non-negative.
pub fn validate_equity(equity: f64) -> Result<(), DrawdownError> {
    if equity.is_finite() && equity >= 0.0 {
        Ok(())
    } else {
        Err(DrawdownError::InvalidEquity)
    }
}

/// Drawdown fraction of `current_equity` below `peak_equity`.
///
/// Returns `Some(0.0)` when current equity is at or above the peak or the
/// peak is zero, and `None` for negative or non-finite inputs.
pub fn drawdown_fraction(peak_equity: f64, current_equity: f64) -> Option<f64> {
    if validate_equity(peak_equity).is_err() || validate_equity(current_equity).is_err() {
        return None;
    }
    if peak_equity <= 0.0 || current_equity >= peak_equity {
        return Some(0.0);
    }
    Some(((peak_equity - current_equity) / peak_equity).clamp(0.0, 1.0))
}

/// Classifies a drawdown fraction against a configuration.
///
/// Peaks at or below `min_peak_equity` (including a zero peak) classify as
/// [`DrawdownStatus::InsufficientData`]. This does not account for a latched
/// breach; [`DrawdownGuard::status`] layers that on top.
pub fn classify_drawdown(
    config: &DrawdownConfig,
    peak_equity: f64,
    fraction: f64,
) -> DrawdownStatus {
    if !peak_equity.is_finite()
        || peak_equity <= 0.0
        || peak_equity <= config.min_peak_equity
        || !fraction.is_finite()
    {
        return DrawdownStatus::InsufficientData;
    }
    if fraction >= config.max_drawdown_fraction {
        DrawdownStatus::Breached
    } else if fraction > 0.0 && fraction >= config.warning_fraction {
        DrawdownStatus::Warning
    } else {
        DrawdownStatus::Ok
    }
}

/// Deepest peak-to-trough drawdown fraction in an equity series.
///
/// Returns `None` for an empty series or one containing a negative or
/// non-finite value, and `Some(0.0)` for a single point or a series that
/// never falls below its running peak.
pub fn max_drawdown_fraction(equities: &[f64]) -> Option<f64> {
    if equities.is_empty() {
        return None;
    }
    let mut peak = 0.0_f64;
    let mut deepest = 0.0_f64;
    for &equity in equities {
        validate_equity(equity).ok()?;
        if equity > peak {
            peak = equity;
        }
        let fraction = drawdown_fraction(peak, equity)?;
        if fraction > deepest {
            deepest = fraction;
        }
    }
    Some(deepest)
}

/// Drawdown fraction of the last point in a series below the series peak.
///
/// Returns `None` for an empty series or one containing a negative or
/// non-finite value.
pub fn current_drawdown_fraction(equities: &[f64]) -> Option<f64> {
    let (&last, _) = equities.split_last()?;
    let mut peak = 0.0_f64;
    for &equity in equities {
        validate_equity(equity).ok()?;
        if equity > peak {
            peak = equity;
        }
    }
    drawdown_fraction(peak, last)
}

/// Gain fraction needed to recover from a drawdown fraction.
///
/// A 20% drawdown needs a 25% gain, so this returns `0.25` for `0.20`.
/// Returns `None` outside `[0.0, 1.0)`; a 100% drawdown cannot recover.
pub fn recovery_gain_fraction(fraction: f64) -> Option<f64> {
    if !fraction.is_finite() || fraction < 0.0 || fraction >= 1.0 {
        return None;
    }
    Some(fraction / (1.0 - fraction))
}

/// Converts a fraction such as `0.20` to a percentage such as `20.0`.
///
/// Returns `None` for non-finite input. Negative fractions are converted
/// as-is so callers can format signed values.
pub fn fraction_to_percent(fraction: f64) -> Option<f64> {
    if fraction.is_finite() {
        Some(fraction * 100.0)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EPSILON: f64 = 1e-9;

    fn assert_close(actual: f64, expected: f64) {
        assert!(
            (actual - expected).abs() < EPSILON,
            "expected {expected}, got {actual}"
        );
    }

    fn guard() -> DrawdownGuard {
        let config = DrawdownConfig::new(0.20, 0.15, 0.0).expect("valid config");
        DrawdownGuard::new(config).expect("valid guard")
    }

    #[test]
    fn tracks_peak_and_reports_drawdown() {
        let mut guard = guard();
        assert_eq!(guard.status(), DrawdownStatus::InsufficientData);
        assert!(guard.allows_trading());

        let snapshot = guard.observe(1_000.0).expect("observe peak");
        assert_eq!(snapshot.status, DrawdownStatus::Ok);
        assert_close(snapshot.drawdown_fraction, 0.0);

        guard.observe(1_200.0).expect("observe higher peak");
        let snapshot = guard.observe(1_020.0).expect("observe dip");
        assert_close(snapshot.peak_equity, 1_200.0);
        assert_close(snapshot.drawdown_amount, 180.0);
        assert_close(snapshot.drawdown_fraction, 0.15);
        assert_eq!(snapshot.status, DrawdownStatus::Warning);
        assert_close(snapshot.headroom_fraction, 0.05);
        assert_close(snapshot.breach_floor_equity, 960.0);
        assert_eq!(snapshot.observations, 3);
        assert!(guard.allows_trading());
    }

    #[test]
    fn breach_latches_until_rebase() {
        let mut guard = guard();
        guard.observe(1_000.0).expect("observe peak");
        let snapshot = guard.observe(800.0).expect("observe breach");
        assert_eq!(snapshot.status, DrawdownStatus::Breached);
        assert_close(snapshot.headroom_fraction, 0.0);
        assert!(!guard.allows_trading());
        assert_eq!(guard.breach_count, 1);

        // Recovery alone does not clear a latched breach.
        let snapshot = guard.observe(1_500.0).expect("observe recovery");
        assert_eq!(snapshot.status, DrawdownStatus::Breached);
        assert!(!guard.allows_trading());
        assert_eq!(guard.breach_count, 1);

        let snapshot = guard.rebase(1_500.0).expect("rebase after review");
        assert_eq!(snapshot.status, DrawdownStatus::Ok);
        assert!(guard.allows_trading());
        assert_eq!(guard.breach_count, 1);
    }

    #[test]
    fn breach_count_counts_transitions_not_observations() {
        let mut guard = guard();
        guard.observe(1_000.0).expect("observe peak");
        guard.observe(700.0).expect("first breach");
        guard.observe(600.0).expect("still breached");
        assert_eq!(guard.breach_count, 1);
        assert_close(guard.max_observed_drawdown_fraction, 0.40);

        guard.reset();
        assert_eq!(guard.breach_count, 0);
        assert_eq!(guard.status(), DrawdownStatus::InsufficientData);
        assert!(guard.snapshot().is_none());
    }

    #[test]
    fn min_peak_equity_suppresses_enforcement() {
        let config = DrawdownConfig::new(0.20, 0.15, 500.0).expect("valid config");
        let mut guard = DrawdownGuard::new(config).expect("valid guard");
        guard.observe(400.0).expect("observe small peak");
        let snapshot = guard.observe(100.0).expect("observe small crash");
        assert_eq!(snapshot.status, DrawdownStatus::InsufficientData);
        assert!(guard.allows_trading());
        assert!(!guard.latched_breach);

        guard.observe(1_000.0).expect("observe enforced peak");
        let snapshot = guard.observe(700.0).expect("observe enforced crash");
        assert_eq!(snapshot.status, DrawdownStatus::Breached);
    }

    #[test]
    fn rejects_invalid_config_and_equity() {
        assert_eq!(
            DrawdownConfig::new(0.0, 0.0, 0.0),
            Err(DrawdownError::InvalidMaxDrawdown)
        );
        assert_eq!(
            DrawdownConfig::new(1.5, 0.1, 0.0),
            Err(DrawdownError::InvalidMaxDrawdown)
        );
        assert_eq!(
            DrawdownConfig::new(0.20, 0.20, 0.0),
            Err(DrawdownError::InvalidWarningFraction)
        );
        assert_eq!(
            DrawdownConfig::new(0.20, 0.10, -1.0),
            Err(DrawdownError::InvalidMinPeakEquity)
        );

        let mut guard = guard();
        assert_eq!(guard.observe(-1.0), Err(DrawdownError::InvalidEquity));
        assert_eq!(guard.observe(f64::NAN), Err(DrawdownError::InvalidEquity));
        assert_eq!(
            guard.observe(f64::INFINITY),
            Err(DrawdownError::InvalidEquity)
        );
        assert_eq!(guard.observations, 0);
        assert!(guard.snapshot().is_none());
    }

    #[test]
    fn series_helpers_handle_empty_and_short_inputs() {
        assert_eq!(max_drawdown_fraction(&[]), None);
        assert_eq!(current_drawdown_fraction(&[]), None);
        assert_close(max_drawdown_fraction(&[100.0]).expect("single"), 0.0);
        assert_eq!(max_drawdown_fraction(&[100.0, f64::NAN]), None);

        let series = [100.0, 120.0, 90.0, 110.0, 60.0];
        assert_close(max_drawdown_fraction(&series).expect("max"), 0.5);
        assert_close(current_drawdown_fraction(&series).expect("current"), 0.5);
        let recovered = [100.0, 80.0, 100.0];
        assert_close(max_drawdown_fraction(&recovered).expect("max"), 0.2);
        assert_close(current_drawdown_fraction(&recovered).expect("now"), 0.0);
    }

    #[test]
    fn recovery_and_percent_helpers() {
        assert_close(recovery_gain_fraction(0.0).expect("zero"), 0.0);
        assert_close(recovery_gain_fraction(0.2).expect("fifth"), 0.25);
        assert_eq!(recovery_gain_fraction(1.0), None);
        assert_eq!(recovery_gain_fraction(-0.1), None);
        assert_close(fraction_to_percent(0.2).expect("percent"), 20.0);
        assert_eq!(fraction_to_percent(f64::NAN), None);
        assert_close(drawdown_fraction(0.0, 0.0).expect("zero peak"), 0.0);
        assert_eq!(drawdown_fraction(-1.0, 0.0), None);

        let mut guard = guard();
        guard.observe(1_000.0).expect("observe peak");
        guard.observe(800.0).expect("observe dip");
        assert_close(guard.recovery_gain_fraction().expect("recovery"), 0.25);
    }
}
