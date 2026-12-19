//! RSI panel view-model: value, thresholds, and oversold state.
//!
//! Wilder RSI (period 7/14; entry cross below 25/30/35; exit at
//! 50/60, 300 bps stop, or 96-bar max hold). Descriptive only: a
//! cross is a strategy condition, not a prediction or an order.
//! Testnet-only; no orders, no keys, no profitability claimed.

/// Honesty footnote shown under the RSI panel.
pub const RSI_PANEL_FOOTNOTE: &str = "RSI is a descriptive momentum reading on closed \
    bars. Oversold or a threshold cross is a strategy condition only; it does not \
    predict a rebound, and no profitability is claimed.";

/// Conventional overbought line drawn on the gauge, display only.
pub const RSI_OVERBOUGHT_LINE: f64 = 70.0;

/// Where the current RSI sits relative to the configured thresholds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RsiZone {
    Oversold,
    Neutral,
    ExitZone,
    Overbought,
    Unknown,
}

impl RsiZone {
    /// Short display label for the zone.
    pub fn label(self) -> &'static str {
        match self {
            Self::Oversold => "OVERSOLD",
            Self::Neutral => "NEUTRAL",
            Self::ExitZone => "EXIT ZONE",
            Self::Overbought => "OVERBOUGHT",
            Self::Unknown => "UNKNOWN",
        }
    }
}

/// Threshold-cross event between the previous and current closed bars.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RsiCross {
    CrossedBelowBuy,
    CrossedAboveExit,
    None,
    Unknown,
}

impl RsiCross {
    /// Plain-language description; a condition, never advice.
    pub fn label(self) -> &'static str {
        match self {
            Self::CrossedBelowBuy => "Crossed below buy threshold (closed bar)",
            Self::CrossedAboveExit => "Crossed above exit threshold (closed bar)",
            Self::None => "No threshold cross on the last closed bar",
            Self::Unknown => "Cross unknown: reading unavailable",
        }
    }
}

/// Configured RSI parameters for one compared variant.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RsiThresholds {
    pub period: usize,
    pub buy_below: f64,
    pub exit_at_or_above: f64,
    pub stop_loss_bps: f64,
    pub max_hold_bars: usize,
}

impl Default for RsiThresholds {
    /// Middle grid point: RSI14, buy below 30, exit at or above 50.
    fn default() -> Self {
        Self {
            period: 14,
            buy_below: 30.0,
            exit_at_or_above: 50.0,
            stop_loss_bps: 300.0,
            max_hold_bars: 96,
        }
    }
}

impl RsiThresholds {
    /// Display-safe copy: non-finite/inverted lines and zero
    /// period/max-hold fall back to defaults; lines clamp to 0..=100.
    pub fn sanitized(self) -> Self {
        let fallback = Self::default();
        let buy = finite_or(self.buy_below, fallback.buy_below).clamp(0.0, 100.0);
        let exit = finite_or(self.exit_at_or_above, fallback.exit_at_or_above).clamp(0.0, 100.0);
        let (buy_below, exit_at_or_above) = if buy < exit {
            (buy, exit)
        } else {
            (fallback.buy_below, fallback.exit_at_or_above)
        };
        Self {
            period: if self.period == 0 {
                fallback.period
            } else {
                self.period
            },
            buy_below,
            exit_at_or_above,
            stop_loss_bps: finite_or(self.stop_loss_bps, fallback.stop_loss_bps).max(0.0),
            max_hold_bars: if self.max_hold_bars == 0 {
                fallback.max_hold_bars
            } else {
                self.max_hold_bars
            },
        }
    }

    /// Parameter summary, for example `RSI14 · buy <30 · exit ≥50`.
    pub fn params_label(self) -> String {
        let t = self.sanitized();
        format!(
            "RSI{} · buy <{} · exit ≥{} · stop {:.0} bps · max hold {} bars",
            t.period,
            format_rsi_value(t.buy_below),
            format_rsi_value(t.exit_at_or_above),
            t.stop_loss_bps,
            t.max_hold_bars,
        )
    }
}

/// Raw panel inputs supplied by the engine layer.
#[derive(Debug, Clone, PartialEq)]
pub struct RsiPanelInput {
    pub value: Option<f64>,
    pub previous: Option<f64>,
    pub thresholds: RsiThresholds,
    pub in_position: bool,
    pub bars_held: Option<usize>,
    pub regime_label: Option<String>,
}

impl Default for RsiPanelInput {
    /// Empty panel at the default thresholds.
    fn default() -> Self {
        Self {
            value: None,
            previous: None,
            thresholds: RsiThresholds::default(),
            in_position: false,
            bars_held: None,
            regime_label: None,
        }
    }
}

/// Display-ready RSI panel.
#[derive(Debug, Clone, PartialEq)]
pub struct RsiPanel {
    pub title: String,
    pub params_label: String,
    pub thresholds: RsiThresholds,
    pub value: Option<f64>,
    pub value_out_of_range: bool,
    pub value_label: String,
    pub previous_label: String,
    pub delta: Option<f64>,
    pub delta_label: String,
    pub zone: RsiZone,
    pub zone_label: String,
    pub is_oversold: bool,
    pub cross: RsiCross,
    pub cross_label: String,
    pub gauge_fraction: f64,
    pub buy_line_fraction: f64,
    pub exit_line_fraction: f64,
    pub overbought_line_fraction: f64,
    pub distance_to_buy: Option<f64>,
    pub distance_to_buy_label: String,
    pub distance_to_exit: Option<f64>,
    pub distance_to_exit_label: String,
    pub position_label: String,
    pub hold_fraction: Option<f64>,
    pub regime_label: String,
    pub footnote: String,
}

impl RsiPanel {
    /// One plain-text summary line for logs and compact layouts.
    pub fn to_line(&self) -> String {
        format!(
            "{}: RSI {} [{}] · {} · {}",
            self.params_label,
            self.value_label,
            self.zone_label,
            self.cross_label,
            self.position_label,
        )
    }
}

fn finite_or(value: f64, fallback: f64) -> f64 {
    if value.is_finite() {
        value
    } else {
        fallback
    }
}

/// Clamps a raw reading for display; non-finite becomes `None`.
pub fn usable_rsi(value: Option<f64>) -> Option<f64> {
    value.filter(|v| v.is_finite()).map(|v| v.clamp(0.0, 100.0))
}

/// Formats an RSI value with one decimal; `n/a` if non-finite, and a
/// value rounding to zero never shows `-0.0`.
pub fn format_rsi_value(value: f64) -> String {
    if !value.is_finite() {
        return "n/a".to_string();
    }
    let body = format!("{:.1}", value.abs());
    if body.bytes().all(|b| b == b'0' || b == b'.') {
        "0.0".to_string()
    } else if value < 0.0 {
        format!("-{body}")
    } else {
        body
    }
}

/// Formats a signed RSI-point distance, for example `-4.2 pts`.
pub fn format_rsi_points(points: Option<f64>) -> String {
    match points {
        Some(value) if value.is_finite() => {
            let sign = if value > 0.0 { "+" } else { "" };
            format!("{sign}{} pts", format_rsi_value(value))
        }
        _ => "n/a".to_string(),
    }
}

/// Classifies a reading against sanitized thresholds. Oversold is
/// strictly below the buy line; the exit zone starts at the exit line.
pub fn classify_rsi(value: Option<f64>, thresholds: RsiThresholds) -> RsiZone {
    let t = thresholds.sanitized();
    match usable_rsi(value) {
        None => RsiZone::Unknown,
        Some(v) if v < t.buy_below => RsiZone::Oversold,
        Some(v) if v >= RSI_OVERBOUGHT_LINE => RsiZone::Overbought,
        Some(v) if v >= t.exit_at_or_above => RsiZone::ExitZone,
        Some(_) => RsiZone::Neutral,
    }
}

/// Detects entry (prev >= buy, current < buy) and exit
/// (prev < exit, current >= exit) crosses. Staying oversold is none.
pub fn detect_rsi_cross(
    previous: Option<f64>,
    current: Option<f64>,
    thresholds: RsiThresholds,
) -> RsiCross {
    let t = thresholds.sanitized();
    match (usable_rsi(previous), usable_rsi(current)) {
        (Some(prev), Some(curr)) if prev >= t.buy_below && curr < t.buy_below => {
            RsiCross::CrossedBelowBuy
        }
        (Some(prev), Some(curr)) if prev < t.exit_at_or_above && curr >= t.exit_at_or_above => {
            RsiCross::CrossedAboveExit
        }
        (Some(_), Some(_)) => RsiCross::None,
        _ => RsiCross::Unknown,
    }
}

fn position_label(input: &RsiPanelInput, max_hold_bars: usize) -> String {
    if !input.in_position {
        return "Flat".to_string();
    }
    match input.bars_held {
        Some(held) if held >= max_hold_bars => {
            format!("In position · held {held}/{max_hold_bars} bars · max hold reached")
        }
        Some(held) => format!("In position · held {held}/{max_hold_bars} bars"),
        None => "In position · hold time unknown".to_string(),
    }
}

/// Builds the display-ready panel from raw inputs.
pub fn build_rsi_panel(input: &RsiPanelInput) -> RsiPanel {
    let thresholds = input.thresholds.sanitized();
    let value = usable_rsi(input.value);
    let previous = usable_rsi(input.previous);
    let zone = classify_rsi(input.value, thresholds);
    let cross = detect_rsi_cross(input.previous, input.value, thresholds);
    let delta = match (previous, value) {
        (Some(prev), Some(curr)) => Some(curr - prev),
        _ => None,
    };
    let distance_to_buy = value.map(|v| v - thresholds.buy_below);
    let distance_to_exit = value.map(|v| thresholds.exit_at_or_above - v);
    let regime_label = input
        .regime_label
        .as_deref()
        .map(str::trim)
        .filter(|label| !label.is_empty())
        .map_or_else(|| "No regime filter".to_string(), str::to_string);
    RsiPanel {
        title: format!("RSI({}) panel", thresholds.period),
        params_label: thresholds.params_label(),
        thresholds,
        value,
        value_out_of_range: input
            .value
            .is_some_and(|v| v.is_finite() && !(0.0..=100.0).contains(&v)),
        value_label: value.map_or_else(|| "n/a".to_string(), format_rsi_value),
        previous_label: previous.map_or_else(|| "n/a".to_string(), format_rsi_value),
        delta,
        delta_label: format_rsi_points(delta),
        zone,
        zone_label: zone.label().to_string(),
        is_oversold: zone == RsiZone::Oversold,
        cross,
        cross_label: cross.label().to_string(),
        gauge_fraction: value.map_or(0.0, |v| v / 100.0),
        buy_line_fraction: thresholds.buy_below / 100.0,
        exit_line_fraction: thresholds.exit_at_or_above / 100.0,
        overbought_line_fraction: RSI_OVERBOUGHT_LINE / 100.0,
        distance_to_buy,
        distance_to_buy_label: format_rsi_points(distance_to_buy),
        distance_to_exit,
        distance_to_exit_label: format_rsi_points(distance_to_exit),
        position_label: position_label(input, thresholds.max_hold_bars),
        hold_fraction: if input.in_position {
            input
                .bars_held
                .map(|held| (held as f64 / thresholds.max_hold_bars as f64).clamp(0.0, 1.0))
        } else {
            None
        },
        regime_label,
        footnote: RSI_PANEL_FOOTNOTE.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(value: Option<f64>, previous: Option<f64>) -> RsiPanelInput {
        RsiPanelInput {
            value,
            previous,
            ..RsiPanelInput::default()
        }
    }

    fn close(actual: f64, expected: f64) {
        assert!((actual - expected).abs() < 1e-9, "{actual} != {expected}");
    }

    #[test]
    fn oversold_cross_below_buy_is_entry_condition() {
        let panel = build_rsi_panel(&input(Some(27.4), Some(31.2)));
        assert_eq!(panel.zone, RsiZone::Oversold);
        assert!(panel.is_oversold);
        assert_eq!(panel.cross, RsiCross::CrossedBelowBuy);
        assert_eq!(panel.value_label, "27.4");
        assert_eq!(panel.previous_label, "31.2");
        assert_eq!(panel.delta_label, "-3.8 pts");
        assert_eq!(panel.distance_to_buy_label, "-2.6 pts");
        assert_eq!(panel.distance_to_exit_label, "+22.6 pts");
        close(panel.gauge_fraction, 0.274);
        close(panel.buy_line_fraction, 0.30);
        close(panel.exit_line_fraction, 0.50);
        assert!(panel.to_line().contains("[OVERSOLD]"));
        assert!(panel.footnote.contains("does not"));
    }

    #[test]
    fn staying_oversold_is_not_a_fresh_cross() {
        let panel = build_rsi_panel(&input(Some(24.0), Some(26.0)));
        assert_eq!(panel.zone, RsiZone::Oversold);
        assert_eq!(panel.cross, RsiCross::None);
        // Exactly on the buy line is neutral, not oversold.
        let on_line = build_rsi_panel(&input(Some(30.0), Some(35.0)));
        assert_eq!(on_line.zone, RsiZone::Neutral);
        assert!(!on_line.is_oversold);
        assert_eq!(on_line.cross, RsiCross::None);
    }

    #[test]
    fn exit_and_overbought_zones_and_exit_cross() {
        let exit = build_rsi_panel(&input(Some(50.0), Some(47.5)));
        assert_eq!(exit.zone, RsiZone::ExitZone);
        assert_eq!(exit.cross, RsiCross::CrossedAboveExit);
        assert_eq!(exit.distance_to_exit_label, "0.0 pts");
        let hot = build_rsi_panel(&input(Some(72.0), Some(71.0)));
        assert_eq!(hot.zone, RsiZone::Overbought);
        assert_eq!(hot.cross, RsiCross::None);
        close(hot.overbought_line_fraction, 0.70);
    }

    #[test]
    fn missing_and_non_finite_readings_are_unknown() {
        for raw in [None, Some(f64::NAN), Some(f64::INFINITY)] {
            let panel = build_rsi_panel(&input(raw, Some(40.0)));
            assert_eq!(panel.zone, RsiZone::Unknown);
            assert_eq!(panel.cross, RsiCross::Unknown);
            assert_eq!(panel.value_label, "n/a");
            assert_eq!(panel.delta, None);
            close(panel.gauge_fraction, 0.0);
        }
        assert_eq!(format_rsi_value(-0.01), "0.0");
        assert_eq!(format_rsi_points(None), "n/a");
        let panel = build_rsi_panel(&input(Some(104.0), Some(90.0)));
        assert!(panel.value_out_of_range);
        assert_eq!(panel.value_label, "100.0");
        close(panel.gauge_fraction, 1.0);
        let low = build_rsi_panel(&input(Some(-3.0), Some(10.0)));
        assert!(low.value_out_of_range);
        assert_eq!(low.zone, RsiZone::Oversold);
        close(low.gauge_fraction, 0.0);
    }

    #[test]
    fn thresholds_sanitize_without_changing_valid_grid_points() {
        let grid = RsiThresholds {
            period: 7,
            buy_below: 25.0,
            exit_at_or_above: 60.0,
            stop_loss_bps: 300.0,
            max_hold_bars: 96,
        };
        assert_eq!(grid.sanitized(), grid);
        assert_eq!(
            grid.params_label(),
            "RSI7 · buy <25.0 · exit ≥60.0 · stop 300 bps · max hold 96 bars"
        );
        let broken = RsiThresholds {
            period: 0,
            buy_below: 60.0,
            exit_at_or_above: 50.0,
            stop_loss_bps: f64::NAN,
            max_hold_bars: 0,
        }
        .sanitized();
        assert_eq!(broken, RsiThresholds::default());
        let clamped = RsiThresholds {
            buy_below: -5.0,
            exit_at_or_above: 140.0,
            ..RsiThresholds::default()
        }
        .sanitized();
        close(clamped.buy_below, 0.0);
        close(clamped.exit_at_or_above, 100.0);
    }

    #[test]
    fn position_hold_and_regime_labels() {
        let flat = build_rsi_panel(&input(Some(45.0), Some(44.0)));
        assert_eq!(flat.position_label, "Flat");
        assert_eq!(flat.hold_fraction, None);
        assert_eq!(flat.regime_label, "No regime filter");
        let mut raw = input(Some(45.0), Some(44.0));
        raw.in_position = true;
        raw.bars_held = Some(48);
        raw.regime_label = Some("  EMA200 slope up  ".to_string());
        let holding = build_rsi_panel(&raw);
        assert_eq!(holding.position_label, "In position · held 48/96 bars");
        close(holding.hold_fraction.expect("fraction"), 0.5);
        assert_eq!(holding.regime_label, "EMA200 slope up");
        raw.bars_held = Some(120);
        let overdue = build_rsi_panel(&raw);
        assert!(overdue.position_label.contains("max hold reached"));
        close(overdue.hold_fraction.expect("fraction"), 1.0);
    }
}
