//! Walk-forward metrics cards model: return, win rate, profit factor, drawdown.
//!
//! This module is a self-contained, `std`-only view model for the GUI. It
//! turns already-measured out-of-sample (OOS) walk-forward results into a
//! small set of display cards (title, formatted value, explanatory subtitle,
//! and a tone the renderer may map to colour). It performs no I/O, runs no
//! backtest, and makes no claim about future performance: it only formats
//! numbers it is given, including negative ones, exactly as measured.
//!
//! Honesty rules baked into the model:
//!
//! * A negative OOS return is shown negative with a negative tone; it is
//!   never hidden, clamped, or reframed as a gain.
//! * The buy-and-hold comparison is shown alongside, so a loss that merely
//!   lost less than the market still reads as a loss.
//! * A profit factor below `1.0` (gross losses exceed gross wins) is toned
//!   as caution, and an undefined profit factor (no losing trades, or no
//!   trades at all) renders as `n/a` rather than infinity.
//! * Non-finite inputs render as [`NOT_AVAILABLE`] with a neutral tone.

/// Label shown when a metric is undefined or non-finite.
pub const NOT_AVAILABLE: &str = "n/a";

/// Which headline metric a card presents.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MetricKind {
    /// Compounded out-of-sample return over all walk-forward folds.
    OosReturn,
    /// Fraction of closed OOS trades that were profitable.
    WinRate,
    /// Gross winning P&L divided by gross losing P&L (absolute value).
    ProfitFactor,
    /// Largest peak-to-trough decline of the OOS equity curve.
    MaxDrawdown,
}

impl MetricKind {
    /// Card title shown in the GUI.
    pub fn title(self) -> &'static str {
        match self {
            MetricKind::OosReturn => "OOS return",
            MetricKind::WinRate => "Win rate",
            MetricKind::ProfitFactor => "Profit factor",
            MetricKind::MaxDrawdown => "Max drawdown",
        }
    }
}

/// Display tone for a card value; the renderer maps this to colour.
///
/// Tone describes the measured number only. A positive tone is not a
/// recommendation and says nothing about future results.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CardTone {
    /// Measured value is favourable (e.g. return above zero).
    Positive,
    /// Measured value is unfavourable (e.g. return below zero).
    Negative,
    /// Measured value warrants caution (e.g. profit factor below 1).
    Caution,
    /// No directional reading (flat, undefined, or non-finite).
    Neutral,
}

/// Measured walk-forward inputs for the cards.
///
/// All fractions are plain ratios: `-0.18` means -18%. Values are expected
/// to come from out-of-sample folds only (parameters selected on train
/// data, evaluated on later test data); this model cannot verify that, so
/// callers must not feed it in-sample numbers.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WfMetricsInput {
    /// Compounded OOS return across folds, as a fraction.
    pub oos_return_frac: f64,
    /// Buy-and-hold return over the same OOS span, as a fraction.
    pub buy_hold_return_frac: f64,
    /// Fraction of closed OOS trades that won, in `0.0..=1.0`.
    pub win_rate_frac: f64,
    /// Gross wins / gross losses; `None` when undefined (no losses).
    pub profit_factor: Option<f64>,
    /// Max peak-to-trough decline as a positive fraction (`0.25` = 25%).
    pub max_drawdown_frac: f64,
    /// Number of closed OOS trades behind the win rate / profit factor.
    pub trade_count: u32,
    /// Number of walk-forward folds behind the OOS return.
    pub fold_count: u32,
}

/// One rendered metrics card.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct MetricCard {
    /// Which metric this card presents.
    pub kind: MetricKind,
    /// Card title, e.g. `"OOS return"`.
    pub title: &'static str,
    /// Formatted headline value, e.g. `"-18.00%"` or `"n/a"`.
    pub value_text: String,
    /// Short context line, e.g. the buy-and-hold comparison.
    pub subtitle: String,
    /// Tone for the headline value.
    pub tone: CardTone,
}

/// Format a fraction as a signed percentage: `-0.18` becomes `"-18.00%"`.
///
/// Non-finite input renders as [`NOT_AVAILABLE`]. A value that rounds to
/// zero at two decimals is shown unsigned (`"0.00%"`), never `"-0.00%"`.
pub fn format_signed_percent(frac: f64) -> String {
    if !frac.is_finite() {
        return NOT_AVAILABLE.to_string();
    }
    let percent = frac * 100.0;
    if !percent.is_finite() {
        return NOT_AVAILABLE.to_string();
    }
    let body = format!("{:.2}", percent.abs());
    if body == "0.00" {
        "0.00%".to_string()
    } else if percent < 0.0 {
        format!("-{body}%")
    } else {
        format!("+{body}%")
    }
}

/// Format an unsigned fraction as a percentage: `0.45` becomes `"45.00%"`.
///
/// Used for win rate and drawdown magnitude, where a sign would mislead.
/// Non-finite input renders as [`NOT_AVAILABLE`].
pub fn format_unsigned_percent(frac: f64) -> String {
    if !frac.is_finite() {
        return NOT_AVAILABLE.to_string();
    }
    let percent = frac.abs() * 100.0;
    if !percent.is_finite() {
        return NOT_AVAILABLE.to_string();
    }
    format!("{percent:.2}%")
}

/// Tone for a signed return fraction: positive, negative, or neutral.
///
/// Non-finite input and values that round to `0.00%` are neutral, so the
/// colour never contradicts the displayed text.
pub fn return_tone(frac: f64) -> CardTone {
    if !frac.is_finite() || format_signed_percent(frac) == "0.00%" {
        CardTone::Neutral
    } else if frac > 0.0 {
        CardTone::Positive
    } else {
        CardTone::Negative
    }
}

/// Tone for a profit factor: below 1 is caution, exactly 1 is neutral.
///
/// `None`, negative, or non-finite values are neutral because the ratio is
/// undefined or invalid, not because performance was good.
pub fn profit_factor_tone(profit_factor: Option<f64>) -> CardTone {
    match profit_factor {
        Some(pf) if pf.is_finite() && pf > 1.0 => CardTone::Positive,
        Some(pf) if pf.is_finite() && (0.0..1.0).contains(&pf) => CardTone::Caution,
        _ => CardTone::Neutral,
    }
}

/// Build the four headline cards in display order.
///
/// The OOS return subtitle always carries the buy-and-hold comparison and
/// the fold count; win rate and profit factor subtitles carry the trade
/// count, so small-sample numbers cannot masquerade as robust ones.
pub fn build_metric_cards(input: &WfMetricsInput) -> Vec<MetricCard> {
    let win_rate_valid = input.win_rate_frac.is_finite()
        && (0.0..=1.0).contains(&input.win_rate_frac)
        && input.trade_count > 0;
    let drawdown_valid = input.max_drawdown_frac.is_finite() && input.max_drawdown_frac >= 0.0;
    vec![
        MetricCard {
            kind: MetricKind::OosReturn,
            title: MetricKind::OosReturn.title(),
            value_text: format_signed_percent(input.oos_return_frac),
            subtitle: format!(
                "buy & hold {} over {} folds (out-of-sample)",
                format_signed_percent(input.buy_hold_return_frac),
                input.fold_count,
            ),
            tone: return_tone(input.oos_return_frac),
        },
        MetricCard {
            kind: MetricKind::WinRate,
            title: MetricKind::WinRate.title(),
            value_text: if win_rate_valid {
                format_unsigned_percent(input.win_rate_frac)
            } else {
                NOT_AVAILABLE.to_string()
            },
            subtitle: format!("of {} closed OOS trades", input.trade_count),
            tone: CardTone::Neutral,
        },
        MetricCard {
            kind: MetricKind::ProfitFactor,
            title: MetricKind::ProfitFactor.title(),
            value_text: match input.profit_factor {
                Some(pf) if pf.is_finite() && pf >= 0.0 => format!("{pf:.2}"),
                _ => NOT_AVAILABLE.to_string(),
            },
            subtitle: "gross wins / gross losses (OOS)".to_string(),
            tone: profit_factor_tone(input.profit_factor),
        },
        MetricCard {
            kind: MetricKind::MaxDrawdown,
            title: MetricKind::MaxDrawdown.title(),
            value_text: if drawdown_valid {
                format!("-{}", format_unsigned_percent(input.max_drawdown_frac))
            } else {
                NOT_AVAILABLE.to_string()
            },
            subtitle: "peak-to-trough, OOS equity".to_string(),
            tone: if drawdown_valid && input.max_drawdown_frac > 0.0 {
                CardTone::Negative
            } else {
                CardTone::Neutral
            },
        },
    ]
}

/// Look up one card by kind from a built card list.
pub fn card_for(cards: &[MetricCard], kind: MetricKind) -> Option<&MetricCard> {
    cards.iter().find(|card| card.kind == kind)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Measured Step 4 shape: 8 folds, OOS about -18%, buy & hold about -24%.
    fn measured_input() -> WfMetricsInput {
        WfMetricsInput {
            oos_return_frac: -0.18,
            buy_hold_return_frac: -0.24,
            win_rate_frac: 0.42,
            profit_factor: Some(0.81),
            max_drawdown_frac: 0.21,
            trade_count: 57,
            fold_count: 8,
        }
    }

    #[test]
    fn negative_oos_return_is_shown_negative_with_benchmark() {
        let cards = build_metric_cards(&measured_input());
        assert_eq!(cards.len(), 4);
        let card = card_for(&cards, MetricKind::OosReturn).expect("return card");
        assert_eq!(card.title, "OOS return");
        assert_eq!(card.value_text, "-18.00%");
        assert_eq!(card.tone, CardTone::Negative);
        assert!(card.subtitle.contains("buy & hold -24.00%"));
        assert!(card.subtitle.contains("8 folds"));
    }

    #[test]
    fn win_rate_and_drawdown_format_as_unsigned_magnitudes() {
        let cards = build_metric_cards(&measured_input());
        let win = card_for(&cards, MetricKind::WinRate).expect("win card");
        assert_eq!(win.value_text, "42.00%");
        assert_eq!(win.tone, CardTone::Neutral);
        assert!(win.subtitle.contains("57 closed OOS trades"));
        let dd = card_for(&cards, MetricKind::MaxDrawdown).expect("dd card");
        assert_eq!(dd.value_text, "-21.00%");
        assert_eq!(dd.tone, CardTone::Negative);
    }

    #[test]
    fn profit_factor_below_one_is_caution_above_one_positive() {
        let cards = build_metric_cards(&measured_input());
        let pf = card_for(&cards, MetricKind::ProfitFactor).expect("pf card");
        assert_eq!(pf.value_text, "0.81");
        assert_eq!(pf.tone, CardTone::Caution);
        assert_eq!(profit_factor_tone(Some(1.35)), CardTone::Positive);
        assert_eq!(profit_factor_tone(Some(1.0)), CardTone::Neutral);
        assert_eq!(profit_factor_tone(Some(0.0)), CardTone::Caution);
    }

    #[test]
    fn undefined_profit_factor_renders_not_available() {
        let mut input = measured_input();
        input.profit_factor = None;
        let cards = build_metric_cards(&input);
        let pf = card_for(&cards, MetricKind::ProfitFactor).expect("pf card");
        assert_eq!(pf.value_text, NOT_AVAILABLE);
        assert_eq!(pf.tone, CardTone::Neutral);
        assert_eq!(profit_factor_tone(Some(f64::INFINITY)), CardTone::Neutral);
        assert_eq!(profit_factor_tone(Some(-0.5)), CardTone::Neutral);
    }

    #[test]
    fn signed_percent_handles_sign_zero_and_non_finite() {
        assert_eq!(format_signed_percent(0.1234), "+12.34%");
        assert_eq!(format_signed_percent(-0.05), "-5.00%");
        assert_eq!(format_signed_percent(0.0), "0.00%");
        assert_eq!(format_signed_percent(-0.00001), "0.00%");
        assert_eq!(format_signed_percent(f64::NAN), NOT_AVAILABLE);
        assert_eq!(format_signed_percent(f64::INFINITY), NOT_AVAILABLE);
        assert_eq!(format_unsigned_percent(0.5), "50.00%");
        assert_eq!(format_unsigned_percent(f64::NAN), NOT_AVAILABLE);
    }

    #[test]
    fn return_tone_never_contradicts_displayed_text() {
        assert_eq!(return_tone(0.02), CardTone::Positive);
        assert_eq!(return_tone(-0.02), CardTone::Negative);
        assert_eq!(return_tone(0.0), CardTone::Neutral);
        assert_eq!(return_tone(-0.00001), CardTone::Neutral);
        assert_eq!(return_tone(f64::NAN), CardTone::Neutral);
    }

    #[test]
    fn invalid_inputs_degrade_to_not_available() {
        let input = WfMetricsInput {
            oos_return_frac: f64::NAN,
            buy_hold_return_frac: f64::INFINITY,
            win_rate_frac: 1.40,
            profit_factor: Some(f64::NAN),
            max_drawdown_frac: -0.10,
            trade_count: 0,
            fold_count: 0,
        };
        let cards = build_metric_cards(&input);
        for card in &cards {
            assert_eq!(card.value_text, NOT_AVAILABLE, "{}", card.title);
            assert_eq!(card.tone, CardTone::Neutral, "{}", card.title);
        }
        assert!(cards[0].subtitle.contains(NOT_AVAILABLE));
    }

    #[test]
    fn zero_trades_means_no_win_rate_claim() {
        let mut input = measured_input();
        input.trade_count = 0;
        let cards = build_metric_cards(&input);
        let win = card_for(&cards, MetricKind::WinRate).expect("win card");
        assert_eq!(win.value_text, NOT_AVAILABLE);
        assert!(card_for(&cards, MetricKind::OosReturn).is_some());
    }
}
