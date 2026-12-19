//! Entry-rule helpers for the RSI mean-reversion strategies.
//!
//! An entry signal is a *cross into oversold* on a closed bar: previous RSI
//! at or above the buy threshold, current RSI strictly below it. Staying
//! below does not re-trigger, so one oversold episode yields at most one
//! signal. An optional regime gate (EMA200 slope up over 96 bars, ADX14
//! below 25, or ATR14/close at or below 0.004) can veto the signal.
//!
//! This module evaluates already-computed indicator values only; it computes
//! no indicators and places no orders. Missing or non-finite values never
//! produce an entry. A signal on bar `i` fills at bar `i + 1`'s open (see
//! [`next_open_fill_index`]). Nothing here claims profitability; that is
//! decided only by walk-forward out-of-sample results after costs.

use std::fmt;

/// Default ADX ceiling for the ranging gate: ADX14 strictly below 25.
pub const DEFAULT_ADX_MAX: f64 = 25.0;
/// Default ATR14 / close ceiling for the volatility gate.
pub const DEFAULT_ATR_CLOSE_MAX: f64 = 0.004;

/// Optional regime gate applied on top of the oversold cross.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RegimeGate {
    /// No gate: the oversold cross alone decides.
    #[default]
    None,
    /// EMA200 now strictly above its value 96 bars earlier.
    EmaSlopeUp,
    /// ADX14 strictly below the configured ceiling (ranging market).
    AdxRanging,
    /// ATR14 / close at or below the configured ceiling.
    AtrVolatility,
}

impl RegimeGate {
    /// Short stable label for reports, e.g. `"ema200-slope-up"`.
    pub fn label(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::EmaSlopeUp => "ema200-slope-up",
            Self::AdxRanging => "adx14-ranging",
            Self::AtrVolatility => "atr14-volatility",
        }
    }

    /// Whether this gate needs regime inputs to be evaluated.
    pub fn requires_inputs(self) -> bool {
        !matches!(self, Self::None)
    }
}

/// Why an [`EntryRule`] could not be constructed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryRuleError {
    /// Buy threshold was non-finite or outside `(0, 100)`.
    InvalidThreshold,
    /// ADX ceiling was non-finite or outside `(0, 100]`.
    InvalidAdxMax,
    /// ATR/close ceiling was non-finite or not positive.
    InvalidAtrCloseMax,
}

impl fmt::Display for EntryRuleError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::InvalidThreshold => "buy threshold must be finite and in (0, 100)",
            Self::InvalidAdxMax => "ADX ceiling must be finite and in (0, 100]",
            Self::InvalidAtrCloseMax => "ATR/close ceiling must be finite and positive",
        })
    }
}

impl std::error::Error for EntryRuleError {}

/// A validated entry rule: oversold threshold plus optional regime gate.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EntryRule {
    /// RSI level the current bar must cross strictly below to signal.
    pub buy_threshold: f64,
    /// Regime gate applied after the cross, if any.
    pub regime: RegimeGate,
    /// ADX ceiling used by [`RegimeGate::AdxRanging`].
    pub adx_max: f64,
    /// ATR/close ceiling used by [`RegimeGate::AtrVolatility`].
    pub atr_close_max: f64,
}

impl EntryRule {
    /// Build a rule with the default gate ceilings. The Step 5 grid uses
    /// thresholds 25, 30, and 35; any finite value in `(0, 100)` is allowed.
    pub fn new(buy_threshold: f64, regime: RegimeGate) -> Result<Self, EntryRuleError> {
        Self::with_ceilings(
            buy_threshold,
            regime,
            DEFAULT_ADX_MAX,
            DEFAULT_ATR_CLOSE_MAX,
        )
    }

    /// Build a rule with explicit gate ceilings.
    pub fn with_ceilings(
        buy_threshold: f64,
        regime: RegimeGate,
        adx_max: f64,
        atr_close_max: f64,
    ) -> Result<Self, EntryRuleError> {
        if !buy_threshold.is_finite() || buy_threshold <= 0.0 || buy_threshold >= 100.0 {
            return Err(EntryRuleError::InvalidThreshold);
        }
        if !adx_max.is_finite() || adx_max <= 0.0 || adx_max > 100.0 {
            return Err(EntryRuleError::InvalidAdxMax);
        }
        if !atr_close_max.is_finite() || atr_close_max <= 0.0 {
            return Err(EntryRuleError::InvalidAtrCloseMax);
        }
        Ok(Self {
            buy_threshold,
            regime,
            adx_max,
            atr_close_max,
        })
    }
}

/// Already-computed regime indicator values for one closed bar. Only the
/// fields the selected gate needs must be present; the rest may stay `None`.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct RegimeInputs {
    /// EMA200 on the current closed bar.
    pub ema_now: Option<f64>,
    /// EMA200 96 bars before the current bar.
    pub ema_lookback: Option<f64>,
    /// ADX14 on the current closed bar.
    pub adx: Option<f64>,
    /// ATR14 on the current closed bar.
    pub atr: Option<f64>,
    /// Close of the current bar, for the ATR/close ratio.
    pub close: Option<f64>,
}

impl RegimeInputs {
    /// ATR14 / close, or `None` when a value is missing/non-finite, the ATR
    /// is negative, or the close is not positive.
    pub fn atr_close_ratio(&self) -> Option<f64> {
        let atr = finite(self.atr)?;
        let close = finite(self.close)?;
        if atr < 0.0 || close <= 0.0 {
            return None;
        }
        Some(atr / close)
    }
}

/// Outcome of evaluating an entry rule on one closed bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryDecision {
    /// Cross into oversold occurred and the regime gate passed (or none).
    Enter,
    /// No cross into oversold on this bar.
    NoCross,
    /// Cross occurred but the regime gate vetoed it.
    BlockedByRegime,
    /// A needed indicator value was missing (e.g. still in warm-up).
    InsufficientData,
    /// A needed RSI value was present but non-finite.
    InvalidInput,
}

/// Full result of one entry evaluation, including why it decided as it did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EntryEvaluation {
    /// The decision itself.
    pub decision: EntryDecision,
    /// Whether RSI crossed into oversold on this bar.
    pub crossed_into_oversold: bool,
    /// Regime verdict when a gate ran: `Some(true)` passed, `Some(false)`
    /// vetoed, `None` when no gate ran or it could not be evaluated.
    pub regime_passed: Option<bool>,
}

impl EntryEvaluation {
    /// Whether this evaluation is an entry signal.
    pub fn should_enter(&self) -> bool {
        matches!(self.decision, EntryDecision::Enter)
    }
}

/// Whether `rsi` is strictly below `threshold`. Non-finite is never oversold.
pub fn is_oversold(rsi: f64, threshold: f64) -> bool {
    rsi.is_finite() && threshold.is_finite() && rsi < threshold
}

/// Whether RSI crossed from at-or-above `threshold` to strictly below it.
///
/// `None` (warm-up) and non-finite values never cross. Exactly at the
/// threshold is the non-oversold side: `30.0 -> 29.9` crosses a 30
/// threshold, `29.9 -> 29.8` and `31.0 -> 30.0` do not.
pub fn crossed_into_oversold(prev: Option<f64>, curr: Option<f64>, threshold: f64) -> bool {
    match (finite(prev), finite(curr)) {
        (Some(p), Some(c)) if threshold.is_finite() => p >= threshold && c < threshold,
        _ => false,
    }
}

/// Evaluate only the regime gate: `Some(true/false)` for pass/veto, `None`
/// when a needed value is missing or invalid. [`RegimeGate::None`] always
/// passes. Boundaries follow the Step 5 spec: EMA slope strictly up, ADX
/// strictly below its ceiling, ATR/close at or below its ceiling.
pub fn regime_passes(rule: &EntryRule, inputs: &RegimeInputs) -> Option<bool> {
    match rule.regime {
        RegimeGate::None => Some(true),
        RegimeGate::EmaSlopeUp => Some(finite(inputs.ema_now)? > finite(inputs.ema_lookback)?),
        RegimeGate::AdxRanging => {
            let adx = finite(inputs.adx)?;
            (0.0..=100.0).contains(&adx).then_some(adx < rule.adx_max)
        }
        RegimeGate::AtrVolatility => Some(inputs.atr_close_ratio()? <= rule.atr_close_max),
    }
}

/// Evaluate the full entry rule on one closed bar. Missing/invalid RSI is
/// reported first, then absence of a cross, then the regime veto; the gate
/// is only consulted when a cross occurred, so a no-cross bar never reports
/// [`EntryDecision::BlockedByRegime`].
pub fn evaluate_entry(
    rule: &EntryRule,
    prev_rsi: Option<f64>,
    curr_rsi: Option<f64>,
    inputs: &RegimeInputs,
) -> EntryEvaluation {
    let plain = |decision| EntryEvaluation {
        decision,
        crossed_into_oversold: false,
        regime_passed: None,
    };
    if prev_rsi.is_none() || curr_rsi.is_none() {
        return plain(EntryDecision::InsufficientData);
    }
    if finite(prev_rsi).is_none() || finite(curr_rsi).is_none() {
        return plain(EntryDecision::InvalidInput);
    }
    if !crossed_into_oversold(prev_rsi, curr_rsi, rule.buy_threshold) {
        return plain(EntryDecision::NoCross);
    }
    let crossed = |decision, regime_passed| EntryEvaluation {
        decision,
        crossed_into_oversold: true,
        regime_passed,
    };
    if !rule.regime.requires_inputs() {
        return crossed(EntryDecision::Enter, None);
    }
    match regime_passes(rule, inputs) {
        Some(true) => crossed(EntryDecision::Enter, Some(true)),
        Some(false) => crossed(EntryDecision::BlockedByRegime, Some(false)),
        None => crossed(EntryDecision::InsufficientData, None),
    }
}

/// Indices of bars where the rule signals entry over an RSI series.
///
/// `regime_ok[i]` is the precomputed gate verdict for bar `i`; it is only
/// consulted for gated rules, and a missing/short slice vetoes gated signals
/// rather than guessing. Bar 0 never signals (no previous bar). Indices are
/// signal (closed) bars — fills belong to the following bar's open.
pub fn entry_signal_indices(
    rule: &EntryRule,
    rsi: &[Option<f64>],
    regime_ok: &[Option<bool>],
) -> Vec<usize> {
    (1..rsi.len())
        .filter(|&i| crossed_into_oversold(rsi[i - 1], rsi[i], rule.buy_threshold))
        .filter(|&i| !rule.regime.requires_inputs() || matches!(regime_ok.get(i), Some(Some(true))))
        .collect()
}

/// Bar index whose open fills a signal from `signal_index`, if it exists.
/// `None` on the last bar, so a trailing signal drops instead of filling at
/// its own close.
pub fn next_open_fill_index(signal_index: usize, bar_count: usize) -> Option<usize> {
    signal_index.checked_add(1).filter(|&fill| fill < bar_count)
}

/// Keep a value only when present and finite.
fn finite(value: Option<f64>) -> Option<f64> {
    value.filter(|v| v.is_finite())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rule(threshold: f64, regime: RegimeGate) -> EntryRule {
        EntryRule::new(threshold, regime).expect("valid test rule")
    }

    fn eval(rule: &EntryRule, prev: Option<f64>, curr: Option<f64>) -> EntryEvaluation {
        evaluate_entry(rule, prev, curr, &RegimeInputs::default())
    }

    #[test]
    fn cross_below_threshold_signals_without_gate() {
        let e = eval(&rule(30.0, RegimeGate::None), Some(31.5), Some(29.9));
        assert!(e.should_enter() && e.crossed_into_oversold);
        assert_eq!(e.regime_passed, None);
    }

    #[test]
    fn staying_oversold_does_not_retrigger() {
        assert!(!crossed_into_oversold(Some(29.9), Some(28.0), 30.0));
        assert!(crossed_into_oversold(Some(30.0), Some(29.9), 30.0));
        assert!(!crossed_into_oversold(Some(31.0), Some(30.0), 30.0));
        let e = eval(&rule(30.0, RegimeGate::None), Some(28.0), Some(27.0));
        assert_eq!(e.decision, EntryDecision::NoCross);
    }

    #[test]
    fn missing_or_nonfinite_rsi_never_enters() {
        let r = rule(25.0, RegimeGate::None);
        assert_eq!(
            eval(&r, None, Some(20.0)).decision,
            EntryDecision::InsufficientData
        );
        assert_eq!(
            eval(&r, Some(40.0), Some(f64::NAN)).decision,
            EntryDecision::InvalidInput
        );
        assert!(!crossed_into_oversold(
            Some(f64::INFINITY),
            Some(10.0),
            25.0
        ));
        assert!(!is_oversold(f64::NAN, 30.0) && is_oversold(29.0, 30.0));
    }

    #[test]
    fn ema_slope_gate_passes_only_when_strictly_up() {
        let r = rule(30.0, RegimeGate::EmaSlopeUp);
        let at = |now, before| {
            let inputs = RegimeInputs {
                ema_now: Some(now),
                ema_lookback: Some(before),
                ..Default::default()
            };
            evaluate_entry(&r, Some(32.0), Some(29.0), &inputs)
        };
        assert!(at(101.0, 100.0).should_enter());
        assert_eq!(at(101.0, 100.0).regime_passed, Some(true));
        assert_eq!(at(100.0, 100.0).decision, EntryDecision::BlockedByRegime);
        assert_eq!(at(99.0, 100.0).decision, EntryDecision::BlockedByRegime);
        // Cross but EMA still in warm-up: insufficient data, not a veto.
        let warm = eval(&r, Some(32.0), Some(29.0));
        assert_eq!(warm.decision, EntryDecision::InsufficientData);
        assert!(warm.crossed_into_oversold);
    }

    #[test]
    fn adx_gate_boundary_is_strict() {
        let r = rule(35.0, RegimeGate::AdxRanging);
        let at = |adx| RegimeInputs {
            adx: Some(adx),
            ..Default::default()
        };
        assert_eq!(regime_passes(&r, &at(24.9)), Some(true));
        assert_eq!(regime_passes(&r, &at(25.0)), Some(false));
        assert_eq!(regime_passes(&r, &at(40.0)), Some(false));
        // Out-of-range or missing ADX is unavailable data, not pass/veto.
        assert_eq!(regime_passes(&r, &at(101.0)), None);
        assert_eq!(regime_passes(&r, &RegimeInputs::default()), None);
        // No cross: gate is never consulted, so no regime-block report.
        let inputs = at(60.0);
        let e = evaluate_entry(&r, Some(50.0), Some(45.0), &inputs);
        assert_eq!(e.decision, EntryDecision::NoCross);
        assert_eq!(e.regime_passed, None);
    }

    #[test]
    fn atr_gate_boundary_is_inclusive_and_ratio_checked() {
        let r = rule(30.0, RegimeGate::AtrVolatility);
        let at = |atr, close| RegimeInputs {
            atr: Some(atr),
            close: Some(close),
            ..Default::default()
        };
        // 4.0 / 1000.0 = 0.004, exactly at the ceiling: passes.
        assert_eq!(regime_passes(&r, &at(4.0, 1000.0)), Some(true));
        assert_eq!(regime_passes(&r, &at(4.1, 1000.0)), Some(false));
        assert_eq!(regime_passes(&r, &at(1.0, 0.0)), None);
        assert_eq!(regime_passes(&r, &at(-1.0, 1000.0)), None);
        let ratio = at(3.0, 1000.0).atr_close_ratio().unwrap();
        assert!((ratio - 0.003).abs() < 1e-12);
    }

    #[test]
    fn series_indices_respect_crosses_and_gate() {
        let rsi = [
            None,
            Some(40.0),
            Some(29.0), // cross below 30 -> signal
            Some(27.0), // stays oversold -> no signal
            Some(45.0),
            Some(28.0), // cross -> signal unless gated out
            Some(50.0),
            Some(29.5), // cross -> signal
        ];
        let ungated = entry_signal_indices(&rule(30.0, RegimeGate::None), &rsi, &[]);
        assert_eq!(ungated, vec![2, 5, 7]);
        let gate = [
            None,
            None,
            Some(true),
            Some(true),
            Some(true),
            Some(false), // vetoes the bar-5 cross
            Some(true),
            None, // unavailable vetoes the bar-7 cross
        ];
        let gated = entry_signal_indices(&rule(30.0, RegimeGate::AdxRanging), &rsi, &gate);
        assert_eq!(gated, vec![2]);
        // A short gate slice must not panic and must not guess a pass.
        let short = entry_signal_indices(&rule(30.0, RegimeGate::AdxRanging), &rsi, &gate[..3]);
        assert_eq!(short, vec![2]);
    }

    #[test]
    fn fill_belongs_to_next_open_and_trailing_signal_drops() {
        assert_eq!(next_open_fill_index(2, 8), Some(3));
        assert_eq!(next_open_fill_index(7, 8), None);
        assert_eq!(next_open_fill_index(0, 0), None);
        assert_eq!(next_open_fill_index(usize::MAX, usize::MAX), None);
    }

    #[test]
    fn invalid_rule_parameters_are_rejected() {
        use EntryRuleError::*;
        assert_eq!(EntryRule::new(0.0, RegimeGate::None), Err(InvalidThreshold));
        assert_eq!(
            EntryRule::new(100.0, RegimeGate::None),
            Err(InvalidThreshold)
        );
        assert_eq!(
            EntryRule::new(f64::NAN, RegimeGate::None),
            Err(InvalidThreshold)
        );
        let bad_adx = EntryRule::with_ceilings(30.0, RegimeGate::AdxRanging, 0.0, 0.004);
        assert_eq!(bad_adx, Err(InvalidAdxMax));
        let bad_atr = EntryRule::with_ceilings(30.0, RegimeGate::AtrVolatility, 25.0, -0.1);
        assert_eq!(bad_atr, Err(InvalidAtrCloseMax));
        let ok = rule(30.0, RegimeGate::AdxRanging);
        assert!((ok.buy_threshold - 30.0).abs() < 1e-12);
        assert!((ok.adx_max - DEFAULT_ADX_MAX).abs() < 1e-12);
        assert!((ok.atr_close_max - DEFAULT_ATR_CLOSE_MAX).abs() < 1e-12);
        assert_eq!(ok.regime.label(), "adx14-ranging");
        assert!(ok.regime.requires_inputs() && !RegimeGate::None.requires_inputs());
    }
}
