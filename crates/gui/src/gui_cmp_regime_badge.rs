//! Regime badge model for the three Step 5 RSI regime filters.
//!
//! RSI variants also run with one regime filter at a time: EMA200
//! slope up over 96 bars, ADX14 below 25, or ATR14/close <= `0.004`.
//! The filters are alternatives, not a combined gate, so each outcome
//! is reported separately and the summary is descriptive only. A
//! passing badge is not evidence of profitability.

/// Bars over which the EMA200 slope is measured (96 x 15m = 24 hours).
pub const EMA_SLOPE_LOOKBACK_BARS: usize = 96;
/// ADX strictly below this value counts as ranging and passes.
pub const ADX_RANGING_MAX_EXCLUSIVE: f64 = 25.0;
/// ADX at or above this is a strong trend (presentation split only).
pub const ADX_STRONG_TREND_MIN: f64 = 40.0;
/// ATR14/close at or below this ratio passes the volatility gate.
pub const ATR_RATIO_MAX: f64 = 0.004;
/// ATR14/close above this is volatile, not merely elevated.
pub const ATR_RATIO_ELEVATED_MAX: f64 = 0.008;

/// Relative EMA slope at or below this magnitude counts as flat.
const EMA_FLAT_EPSILON: f64 = 1e-12;

fn valid_positive(value: f64) -> bool {
    value.is_finite() && value > 0.0
}

/// Which alternative regime filter a variant uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RegimeFilterKind {
    EmaSlope,
    AdxRanging,
    AtrVolatilityGate,
}
impl RegimeFilterKind {
    /// Short filter name for the comparison table header.
    pub fn label(self) -> &'static str {
        match self {
            Self::EmaSlope => "EMA200 slope up (96 bars)",
            Self::AdxRanging => "ADX14 < 25 (ranging)",
            Self::AtrVolatilityGate => "ATR14/close <= 0.004",
        }
    }

    /// All three filter kinds, in comparison-table order.
    pub fn all() -> [Self; 3] {
        [Self::EmaSlope, Self::AdxRanging, Self::AtrVolatilityGate]
    }
}

/// Whether one filter condition held (`Unknown`: missing/invalid).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FilterOutcome {
    Pass,
    Fail,
    Unknown,
}
impl FilterOutcome {
    /// Short outcome label, e.g. `"pass"`.
    pub fn label(self) -> &'static str {
        match self {
            Self::Pass => "pass",
            Self::Fail => "fail",
            Self::Unknown => "unknown",
        }
    }

    /// Theme colour token for the badge; rendering stays in the GUI.
    pub fn color_token(self) -> &'static str {
        match self {
            Self::Pass => "green",
            Self::Fail => "red",
            Self::Unknown => "grey",
        }
    }
}

/// EMA200 slope over 96 bars; only `Rising` passes (strictly up).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EmaTrendState {
    Unknown,
    Rising,
    Flat,
    Falling,
}
impl EmaTrendState {
    /// Short state label, e.g. `"rising"`.
    pub fn label(self) -> &'static str {
        match self {
            Self::Unknown => "unknown",
            Self::Rising => "rising",
            Self::Flat => "flat",
            Self::Falling => "falling",
        }
    }

    /// Outcome of the EMA-slope filter for this state.
    pub fn outcome(self) -> FilterOutcome {
        match self {
            Self::Unknown => FilterOutcome::Unknown,
            Self::Rising => FilterOutcome::Pass,
            Self::Flat | Self::Falling => FilterOutcome::Fail,
        }
    }
}

/// ADX14 state; only `Ranging` (<25) passes, strong trend is >=40.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AdxState {
    Unknown,
    Ranging,
    Trending,
    StrongTrending,
}
impl AdxState {
    /// Short state label, e.g. `"ranging"`.
    pub fn label(self) -> &'static str {
        match self {
            Self::Unknown => "unknown",
            Self::Ranging => "ranging",
            Self::Trending => "trending",
            Self::StrongTrending => "strong trend",
        }
    }

    /// Outcome of the ADX ranging filter for this state.
    pub fn outcome(self) -> FilterOutcome {
        match self {
            Self::Unknown => FilterOutcome::Unknown,
            Self::Ranging => FilterOutcome::Pass,
            Self::Trending | Self::StrongTrending => FilterOutcome::Fail,
        }
    }
}

/// ATR14/close state; only `Calm` (<=`0.004`) passes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AtrState {
    Unknown,
    Calm,
    Elevated,
    Volatile,
}
impl AtrState {
    /// Short state label, e.g. `"calm"`.
    pub fn label(self) -> &'static str {
        match self {
            Self::Unknown => "unknown",
            Self::Calm => "calm",
            Self::Elevated => "elevated",
            Self::Volatile => "volatile",
        }
    }

    /// Outcome of the ATR volatility gate for this state.
    pub fn outcome(self) -> FilterOutcome {
        match self {
            Self::Unknown => FilterOutcome::Unknown,
            Self::Calm => FilterOutcome::Pass,
            Self::Elevated | Self::Volatile => FilterOutcome::Fail,
        }
    }
}

/// Descriptive summary across filters, not a combined gate.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RegimeSummary {
    Incomplete,
    AllPass,
    Mixed,
    AllFail,
}
impl RegimeSummary {
    /// Short summary label, e.g. `"mixed"`.
    pub fn label(self) -> &'static str {
        match self {
            Self::Incomplete => "incomplete",
            Self::AllPass => "all pass",
            Self::Mixed => "mixed",
            Self::AllFail => "all fail",
        }
    }
}

/// Raw readings for one bar; `None` (warm-up) reports unknown.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct RegimeInputs {
    /// EMA200 at the current closed bar.
    pub ema200_now: Option<f64>,
    /// EMA200 [`EMA_SLOPE_LOOKBACK_BARS`] bars before the current bar.
    pub ema200_lookback_ago: Option<f64>,
    /// ADX14 at the current closed bar, in `0..=100`.
    pub adx14: Option<f64>,
    /// ATR14 at the current closed bar, in price units.
    pub atr14: Option<f64>,
    /// Close of the current bar, in the same units as `atr14`.
    pub close: Option<f64>,
}

/// Badge model: one state per filter plus the numbers behind them.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RegimeBadge {
    /// EMA200 slope state over 96 bars.
    pub ema: EmaTrendState,
    /// ADX14 ranging/trending state.
    pub adx: AdxState,
    /// ATR14/close volatility state.
    pub atr: AtrState,
    /// `(ema_now - ema_ago) / ema_ago` when both are valid.
    pub ema_slope_fraction: Option<f64>,
    /// The ADX14 reading, when valid.
    pub adx14: Option<f64>,
    /// `atr14 / close`, when both are valid.
    pub atr_ratio: Option<f64>,
}

impl RegimeBadge {
    /// Classify one bar's readings; thresholds match the strategy
    /// filters exactly, invalid readings give unknown per filter.
    pub fn classify(inputs: RegimeInputs) -> Self {
        let ema_slope_fraction = match (inputs.ema200_now, inputs.ema200_lookback_ago) {
            (Some(now), Some(ago)) if valid_positive(now) && valid_positive(ago) => {
                Some((now - ago) / ago)
            }
            _ => None,
        };
        let ema = match ema_slope_fraction {
            None => EmaTrendState::Unknown,
            Some(s) if s > EMA_FLAT_EPSILON => EmaTrendState::Rising,
            Some(s) if s < -EMA_FLAT_EPSILON => EmaTrendState::Falling,
            Some(_) => EmaTrendState::Flat,
        };
        let adx14 = match inputs.adx14 {
            Some(v) if v.is_finite() && (0.0..=100.0).contains(&v) => Some(v),
            _ => None,
        };
        let adx = match adx14 {
            None => AdxState::Unknown,
            Some(v) if v < ADX_RANGING_MAX_EXCLUSIVE => AdxState::Ranging,
            Some(v) if v < ADX_STRONG_TREND_MIN => AdxState::Trending,
            Some(_) => AdxState::StrongTrending,
        };
        let atr_ratio = match (inputs.atr14, inputs.close) {
            (Some(atr), Some(close)) if atr.is_finite() && atr >= 0.0 && valid_positive(close) => {
                Some(atr / close)
            }
            _ => None,
        };
        let atr = match atr_ratio {
            None => AtrState::Unknown,
            Some(r) if r <= ATR_RATIO_MAX => AtrState::Calm,
            Some(r) if r <= ATR_RATIO_ELEVATED_MAX => AtrState::Elevated,
            Some(_) => AtrState::Volatile,
        };
        Self {
            ema,
            adx,
            atr,
            ema_slope_fraction,
            adx14,
            atr_ratio,
        }
    }

    /// Outcome of one named filter, for the variant that uses it.
    pub fn outcome_for(&self, kind: RegimeFilterKind) -> FilterOutcome {
        match kind {
            RegimeFilterKind::EmaSlope => self.ema.outcome(),
            RegimeFilterKind::AdxRanging => self.adx.outcome(),
            RegimeFilterKind::AtrVolatilityGate => self.atr.outcome(),
        }
    }

    /// Whether one named filter passes; `None` when unknown.
    pub fn passes_filter(&self, kind: RegimeFilterKind) -> Option<bool> {
        match self.outcome_for(kind) {
            FilterOutcome::Pass => Some(true),
            FilterOutcome::Fail => Some(false),
            FilterOutcome::Unknown => None,
        }
    }

    /// Number of the three filters that pass (0 to 3).
    pub fn pass_count(&self) -> usize {
        RegimeFilterKind::all()
            .into_iter()
            .filter(|kind| self.outcome_for(*kind) == FilterOutcome::Pass)
            .count()
    }

    /// Descriptive all/mixed/none summary; see [`RegimeSummary`].
    pub fn summary_state(&self) -> RegimeSummary {
        let unknown = RegimeFilterKind::all()
            .into_iter()
            .any(|kind| self.outcome_for(kind) == FilterOutcome::Unknown);
        if unknown {
            RegimeSummary::Incomplete
        } else if self.pass_count() == 3 {
            RegimeSummary::AllPass
        } else if self.pass_count() == 0 {
            RegimeSummary::AllFail
        } else {
            RegimeSummary::Mixed
        }
    }

    /// One-line summary with readings; claims no profitability.
    pub fn summary(&self) -> String {
        let ema = match self.ema_slope_fraction {
            Some(s) => format!(
                "EMA {} {:+.2}% {}",
                self.ema.label(),
                s * 100.0,
                self.ema.outcome().label()
            ),
            None => "EMA unknown".to_string(),
        };
        let adx = match self.adx14 {
            Some(v) => format!(
                "ADX {v:.1} {} {}",
                self.adx.label(),
                self.adx.outcome().label()
            ),
            None => "ADX unknown".to_string(),
        };
        let atr = match self.atr_ratio {
            Some(r) => format!(
                "ATR/close {r:.4} {} {}",
                self.atr.label(),
                self.atr.outcome().label()
            ),
            None => "ATR/close unknown".to_string(),
        };
        format!(
            "Regime: {} ({ema}, {adx}, {atr})",
            self.summary_state().label()
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Rising EMA, ranging ADX, calm ATR: all three pass.
    fn inputs() -> RegimeInputs {
        RegimeInputs {
            ema200_now: Some(101.2),
            ema200_lookback_ago: Some(100.0),
            adx14: Some(18.0),
            atr14: Some(30.0),
            close: Some(10_000.0),
        }
    }

    fn approx(actual: f64, expected: f64) {
        assert!(
            (actual - expected).abs() < 1e-9,
            "expected {expected}, got {actual}"
        );
    }

    #[test]
    fn all_three_filters_pass() {
        let badge = RegimeBadge::classify(inputs());
        assert_eq!(badge.ema, EmaTrendState::Rising);
        assert_eq!(badge.adx, AdxState::Ranging);
        assert_eq!(badge.atr, AtrState::Calm);
        assert_eq!(badge.pass_count(), 3);
        assert_eq!(badge.summary_state(), RegimeSummary::AllPass);
        approx(badge.ema_slope_fraction.expect("valid EMA"), 0.012);
        approx(badge.atr_ratio.expect("valid ATR"), 0.003);
    }

    #[test]
    fn falling_ema_strong_trend_and_volatile_atr_all_fail() {
        let badge = RegimeBadge::classify(RegimeInputs {
            ema200_now: Some(98.0),
            adx14: Some(45.0),
            atr14: Some(120.0),
            ..inputs()
        });
        assert_eq!(badge.ema, EmaTrendState::Falling);
        assert_eq!(badge.adx, AdxState::StrongTrending);
        assert_eq!(badge.atr, AtrState::Volatile);
        assert_eq!(badge.pass_count(), 0);
        assert_eq!(badge.summary_state(), RegimeSummary::AllFail);
    }

    #[test]
    fn threshold_boundaries_match_strategy_filters() {
        // Flat EMA fails (strictly up), ADX exactly 25 fails (strictly
        // below), ATR ratio exactly 0.004 passes (at or below).
        let badge = RegimeBadge::classify(RegimeInputs {
            ema200_now: Some(100.0),
            adx14: Some(25.0),
            atr14: Some(40.0),
            ..inputs()
        });
        assert_eq!(badge.ema, EmaTrendState::Flat);
        assert_eq!(badge.adx, AdxState::Trending);
        assert_eq!(badge.atr, AtrState::Calm);
        assert_eq!(badge.summary_state(), RegimeSummary::Mixed);
        assert_eq!(badge.pass_count(), 1);
        // Elevated ATR (ratio 0.006) is a presentation split: still fail.
        let elevated = RegimeBadge::classify(RegimeInputs {
            atr14: Some(60.0),
            ..inputs()
        });
        assert_eq!(elevated.atr, AtrState::Elevated);
        assert_eq!(elevated.atr.outcome(), FilterOutcome::Fail);
    }

    #[test]
    fn missing_readings_are_unknown_without_hiding_known_filters() {
        let badge = RegimeBadge::classify(RegimeInputs {
            ema200_now: None,
            ema200_lookback_ago: None,
            ..inputs()
        });
        assert_eq!(badge.ema, EmaTrendState::Unknown);
        assert_eq!(badge.passes_filter(RegimeFilterKind::EmaSlope), None);
        assert_eq!(
            badge.passes_filter(RegimeFilterKind::AdxRanging),
            Some(true)
        );
        assert_eq!(badge.summary_state(), RegimeSummary::Incomplete);
        assert_eq!(
            badge.outcome_for(RegimeFilterKind::EmaSlope),
            FilterOutcome::Unknown
        );
        assert_eq!(
            badge.outcome_for(RegimeFilterKind::AdxRanging),
            FilterOutcome::Pass
        );
        assert_eq!(
            badge.outcome_for(RegimeFilterKind::AtrVolatilityGate),
            FilterOutcome::Pass
        );
        assert_eq!(RegimeFilterKind::all().len(), 3);
        assert_eq!(RegimeFilterKind::AdxRanging.label(), "ADX14 < 25 (ranging)");
    }

    #[test]
    fn invalid_readings_are_unknown() {
        let badge = RegimeBadge::classify(RegimeInputs {
            ema200_now: Some(f64::NAN),
            adx14: Some(140.0),
            atr14: Some(-1.0),
            ..inputs()
        });
        assert_eq!(badge.ema, EmaTrendState::Unknown);
        assert_eq!(badge.adx, AdxState::Unknown);
        assert_eq!(badge.atr, AtrState::Unknown);
        assert_eq!(badge.pass_count(), 0);
        // Zero close would divide by zero: unknown, not a panic.
        let zero = RegimeBadge::classify(RegimeInputs {
            close: Some(0.0),
            ..inputs()
        });
        assert_eq!(zero.atr, AtrState::Unknown);
        assert_eq!(zero.atr_ratio, None);
    }

    #[test]
    fn summary_text_shows_readings_and_states() {
        let badge = RegimeBadge::classify(RegimeInputs {
            atr14: Some(60.0),
            ..inputs()
        });
        assert_eq!(
            badge.summary(),
            "Regime: mixed (EMA rising +1.20% pass, ADX 18.0 ranging pass, ATR/close 0.0060 elevated fail)"
        );
        let unknown = RegimeBadge::classify(RegimeInputs::default());
        assert_eq!(
            unknown.summary(),
            "Regime: incomplete (EMA unknown, ADX unknown, ATR/close unknown)"
        );
        assert_eq!(FilterOutcome::Pass.color_token(), "green");
        assert_eq!(FilterOutcome::Unknown.label(), "unknown");
    }
}
