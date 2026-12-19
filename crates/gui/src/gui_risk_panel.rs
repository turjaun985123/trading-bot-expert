//! Risk panel view-model state for the Trading Bot Expert GUI.
//!
//! This module is deliberately self-contained: it depends only on `std`,
//! performs no network access, and holds no credentials. It models the
//! state a GUI risk panel needs to render — configured limits, the latest
//! account metrics, derived utilisation gauges, warnings, and a manual
//! kill switch — and derives a single overall [`RiskLevel`] from them.
//!
//! The model is market-agnostic. Step 2 of the project targets Binance
//! Spot testnet only, with no live trading; nothing here places orders or
//! makes any claim about profitability or accuracy. [`RiskPanelState::can_trade`]
//! is a display/gating hint for the panel, not an execution guarantee: the
//! core risk engine remains the authority before any order is sent.
//!
//! All floating-point inputs are sanitised on entry: non-finite values
//! (`NaN`, infinities) become `0.0`, percentages are clamped to a sane
//! range, and every division guards against a zero denominator, so empty
//! or malformed snapshots render as an idle panel instead of panicking.

/// Fraction of a limit at which a gauge escalates from safe to caution.
pub const CAUTION_FRACTION: f64 = 0.70;
/// Fraction of a limit at which a gauge escalates from caution to warning.
pub const WARNING_FRACTION: f64 = 0.90;
/// Largest percentage value the panel will display or store.
pub const MAX_PERCENT: f64 = 1_000.0;

/// Overall severity shown by the risk panel, ordered least to most severe.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub enum RiskLevel {
    /// Every gauge is comfortably inside its limit.
    #[default]
    Safe,
    /// At least one gauge is approaching its limit.
    Caution,
    /// At least one gauge is close to its limit.
    Warning,
    /// At least one limit is met or exceeded, or the kill switch is on.
    Breach,
}

impl RiskLevel {
    /// Short label suitable for a panel header or status pill.
    pub fn label(self) -> &'static str {
        match self {
            RiskLevel::Safe => "SAFE",
            RiskLevel::Caution => "CAUTION",
            RiskLevel::Warning => "WARNING",
            RiskLevel::Breach => "BREACH",
        }
    }

    /// Classify a utilisation fraction (`1.0` means exactly at the limit).
    ///
    /// Non-finite or negative fractions classify as [`RiskLevel::Safe`]
    /// only after sanitisation by the caller; here they are treated as
    /// `0.0` so a bad value can never masquerade as a breach or hide one
    /// behind `NaN` comparison semantics.
    pub fn from_fraction(fraction: f64) -> Self {
        let fraction = sanitize_non_negative(fraction);
        if fraction >= 1.0 {
            RiskLevel::Breach
        } else if fraction >= WARNING_FRACTION {
            RiskLevel::Warning
        } else if fraction >= CAUTION_FRACTION {
            RiskLevel::Caution
        } else {
            RiskLevel::Safe
        }
    }

    /// The more severe of two levels.
    pub fn worst(self, other: RiskLevel) -> RiskLevel {
        self.max(other)
    }
}

/// User-configured risk limits displayed and edited in the panel.
///
/// Percentages are expressed in percent units (`5.0` means 5%), not
/// fractions. A limit of `0.0` disables that particular check, which is
/// how a fresh panel with no configuration behaves.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RiskLimits {
    /// Maximum share of equity exposed across all open positions, in %.
    pub max_exposure_pct: f64,
    /// Maximum tolerated loss within one day, in % of starting equity.
    pub max_daily_loss_pct: f64,
    /// Maximum tolerated drawdown from peak equity, in %.
    pub max_drawdown_pct: f64,
    /// Maximum number of simultaneously open positions; `0` disables.
    pub max_open_positions: u32,
}

impl Default for RiskLimits {
    fn default() -> Self {
        RiskLimits {
            max_exposure_pct: 50.0,
            max_daily_loss_pct: 2.0,
            max_drawdown_pct: 10.0,
            max_open_positions: 5,
        }
    }
}

impl RiskLimits {
    /// Limits with every check disabled.
    pub fn disabled() -> Self {
        RiskLimits {
            max_exposure_pct: 0.0,
            max_daily_loss_pct: 0.0,
            max_drawdown_pct: 0.0,
            max_open_positions: 0,
        }
    }

    /// Return a copy with every percentage finite and inside range.
    pub fn sanitized(self) -> Self {
        RiskLimits {
            max_exposure_pct: sanitize_percent(self.max_exposure_pct),
            max_daily_loss_pct: sanitize_percent(self.max_daily_loss_pct),
            max_drawdown_pct: sanitize_percent(self.max_drawdown_pct),
            max_open_positions: self.max_open_positions,
        }
    }

    /// True when at least one check is enabled.
    pub fn any_enabled(self) -> bool {
        let limits = self.sanitized();
        limits.max_exposure_pct > 0.0
            || limits.max_daily_loss_pct > 0.0
            || limits.max_drawdown_pct > 0.0
            || limits.max_open_positions > 0
    }
}

/// Latest account metrics fed into the panel by the application layer.
///
/// Monetary values are in whatever quote currency the account uses; the
/// panel only ever displays ratios derived from them, so it stays
/// market- and currency-agnostic.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct RiskMetrics {
    /// Current account equity.
    pub equity: f64,
    /// Highest equity observed in the tracked window.
    pub peak_equity: f64,
    /// Equity at the start of the current day.
    pub day_start_equity: f64,
    /// Total notional value currently exposed in open positions.
    pub exposed_notional: f64,
    /// Number of currently open positions.
    pub open_positions: u32,
}

impl RiskMetrics {
    /// Return a copy with every monetary value finite and non-negative.
    pub fn sanitized(self) -> Self {
        RiskMetrics {
            equity: sanitize_non_negative(self.equity),
            peak_equity: sanitize_non_negative(self.peak_equity),
            day_start_equity: sanitize_non_negative(self.day_start_equity),
            exposed_notional: sanitize_non_negative(self.exposed_notional),
            open_positions: self.open_positions,
        }
    }

    /// Exposure as a percentage of equity; `0.0` when equity is unknown.
    pub fn exposure_pct(self) -> f64 {
        let metrics = self.sanitized();
        percent_of(metrics.exposed_notional, metrics.equity)
    }

    /// Loss so far today as a positive percentage of day-start equity.
    ///
    /// A profitable or flat day reports `0.0`, never a negative loss.
    pub fn daily_loss_pct(self) -> f64 {
        let metrics = self.sanitized();
        let loss = (metrics.day_start_equity - metrics.equity).max(0.0);
        percent_of(loss, metrics.day_start_equity)
    }

    /// Drawdown from peak equity as a positive percentage of the peak.
    pub fn drawdown_pct(self) -> f64 {
        let metrics = self.sanitized();
        let drop = (metrics.peak_equity - metrics.equity).max(0.0);
        percent_of(drop, metrics.peak_equity)
    }

    /// Signed day profit/loss in currency units (may be negative).
    pub fn daily_pnl(self) -> f64 {
        let metrics = self.sanitized();
        metrics.equity - metrics.day_start_equity
    }
}

/// One rendered gauge row: a labelled utilisation bar for a single limit.
#[derive(Debug, Clone, PartialEq)]
pub struct RiskGauge {
    /// Row label, e.g. `"Exposure"`.
    pub label: String,
    /// Current value in percent units (or a count for position limits).
    pub value: f64,
    /// Configured limit in the same units as `value`; `0.0` if disabled.
    pub limit: f64,
    /// Utilisation fraction clamped to `0.0..=1.0` for bar rendering.
    pub bar_fraction: f64,
    /// Unclamped utilisation fraction; may exceed `1.0` on a breach.
    pub fraction: f64,
    /// Severity derived from `fraction`.
    pub level: RiskLevel,
    /// Whether this check is enabled (limit above zero).
    pub enabled: bool,
}

impl RiskGauge {
    /// Build a gauge from a current value and its limit.
    pub fn new(label: &str, value: f64, limit: f64) -> Self {
        let value = sanitize_non_negative(value);
        let limit = sanitize_non_negative(limit);
        let enabled = limit > 0.0;
        let fraction = if enabled {
            sanitize_non_negative(value / limit)
        } else {
            0.0
        };
        RiskGauge {
            label: label.to_string(),
            value,
            limit,
            bar_fraction: fraction.clamp(0.0, 1.0),
            fraction,
            level: if enabled {
                RiskLevel::from_fraction(fraction)
            } else {
                RiskLevel::Safe
            },
            enabled,
        }
    }

    /// Remaining headroom before the limit, in the gauge's units.
    ///
    /// Never negative: an over-limit gauge reports `0.0` headroom.
    pub fn headroom(&self) -> f64 {
        (self.limit - self.value).max(0.0)
    }

    /// One-line rendering such as `Exposure: 25.0% of 50.0% limit`.
    pub fn summary_line(&self) -> String {
        if self.enabled {
            format!(
                "{}: {:.1}% of {:.1}% limit ({})",
                self.label,
                self.value,
                self.limit,
                self.level.label(),
            )
        } else {
            format!("{}: {:.1}% (no limit set)", self.label, self.value)
        }
    }
}

/// Complete view-model state for the GUI risk panel.
#[derive(Debug, Clone, PartialEq)]
pub struct RiskPanelState {
    /// Configured limits (always stored sanitised).
    pub limits: RiskLimits,
    /// Latest metrics (always stored sanitised).
    pub metrics: RiskMetrics,
    /// Manual kill switch; when on, the panel reports a breach and
    /// [`RiskPanelState::can_trade`] is false regardless of gauges.
    pub kill_switch_on: bool,
    /// Number of metric updates applied since construction or reset.
    pub update_count: u64,
}

impl Default for RiskPanelState {
    fn default() -> Self {
        RiskPanelState::new()
    }
}

impl RiskPanelState {
    /// A fresh panel with default limits and no metrics yet.
    pub fn new() -> Self {
        RiskPanelState::with_limits(RiskLimits::default())
    }

    /// A fresh panel with the given limits and no metrics yet.
    pub fn with_limits(limits: RiskLimits) -> Self {
        RiskPanelState {
            limits: limits.sanitized(),
            metrics: RiskMetrics::default(),
            kill_switch_on: false,
            update_count: 0,
        }
    }

    /// Replace the configured limits, sanitising them on entry.
    pub fn set_limits(&mut self, limits: RiskLimits) {
        self.limits = limits.sanitized();
    }

    /// Apply a fresh metrics snapshot from the application layer.
    pub fn update_metrics(&mut self, metrics: RiskMetrics) {
        let previous_peak = self.metrics.peak_equity;
        self.metrics = metrics.sanitized();
        // Peak equity is monotonic within a session: a stale snapshot
        // reporting a lower peak must not erase drawdown history.
        self.metrics.peak_equity = self
            .metrics
            .peak_equity
            .max(previous_peak)
            .max(self.metrics.equity);
        self.update_count = self.update_count.checked_add(1).unwrap_or(u64::MAX);
    }

    /// Record one additional open position, saturating at `u32::MAX`.
    pub fn note_position_opened(&mut self) {
        self.metrics.open_positions = self
            .metrics
            .open_positions
            .checked_add(1)
            .unwrap_or(u32::MAX);
    }

    /// Record one closed position, never dropping below zero.
    pub fn note_position_closed(&mut self) {
        self.metrics.open_positions = self.metrics.open_positions.saturating_sub(1);
    }

    /// Flip the kill switch and return its new state.
    pub fn toggle_kill_switch(&mut self) -> bool {
        self.kill_switch_on = !self.kill_switch_on;
        self.kill_switch_on
    }

    /// Set the kill switch explicitly.
    pub fn set_kill_switch(&mut self, on: bool) {
        self.kill_switch_on = on;
    }

    /// Clear metrics and the update counter, keeping limits and the
    /// kill-switch state untouched.
    pub fn reset_metrics(&mut self) {
        self.metrics = RiskMetrics::default();
        self.update_count = 0;
    }

    /// The four gauges the panel renders, in display order.
    pub fn gauges(&self) -> Vec<RiskGauge> {
        vec![
            RiskGauge::new(
                "Exposure",
                self.metrics.exposure_pct(),
                self.limits.max_exposure_pct,
            ),
            RiskGauge::new(
                "Daily loss",
                self.metrics.daily_loss_pct(),
                self.limits.max_daily_loss_pct,
            ),
            RiskGauge::new(
                "Drawdown",
                self.metrics.drawdown_pct(),
                self.limits.max_drawdown_pct,
            ),
            RiskGauge::new(
                "Open positions",
                f64::from(self.metrics.open_positions),
                f64::from(self.limits.max_open_positions),
            ),
        ]
    }

    /// Overall severity: the worst enabled gauge, or breach when the
    /// kill switch is on.
    pub fn level(&self) -> RiskLevel {
        if self.kill_switch_on {
            return RiskLevel::Breach;
        }
        self.gauges()
            .iter()
            .filter(|gauge| gauge.enabled)
            .fold(RiskLevel::Safe, |worst, gauge| worst.worst(gauge.level))
    }

    /// True when any enabled limit is met or exceeded.
    pub fn is_breached(&self) -> bool {
        self.level() == RiskLevel::Breach
    }

    /// Panel-level gate: trading controls are enabled only when the kill
    /// switch is off and no limit is breached.
    pub fn can_trade(&self) -> bool {
        !self.kill_switch_on && !self.is_breached()
    }

    /// Human-readable warnings for every gauge at caution or worse,
    /// plus the kill switch. Empty when everything is safe.
    pub fn warnings(&self) -> Vec<String> {
        let mut warnings = Vec::new();
        if self.kill_switch_on {
            warnings.push("Kill switch is ON: trading controls disabled".to_string());
        }
        for gauge in self.gauges() {
            if gauge.enabled && gauge.level >= RiskLevel::Caution {
                warnings.push(format!(
                    "{} at {:.0}% of its limit",
                    gauge.label,
                    gauge.fraction * 100.0,
                ));
            }
        }
        warnings
    }

    /// Header line for the panel, e.g. `Risk: CAUTION (3 updates)`.
    pub fn header_line(&self) -> String {
        format!(
            "Risk: {} ({} updates)",
            self.level().label(),
            self.update_count
        )
    }

    /// Full text rendering of the panel, one line per row.
    ///
    /// Useful for logs, accessibility labels, and snapshot tests; the
    /// graphical panel renders the same state with bars instead.
    pub fn summary_lines(&self) -> Vec<String> {
        let mut lines = vec![self.header_line()];
        for gauge in self.gauges() {
            lines.push(gauge.summary_line());
        }
        lines.extend(self.warnings());
        lines
    }
}

/// Replace non-finite or negative values with `0.0`.
pub fn sanitize_non_negative(value: f64) -> f64 {
    if value.is_finite() && value > 0.0 {
        value
    } else {
        0.0
    }
}

/// Sanitise a percentage: finite, non-negative, at most [`MAX_PERCENT`].
pub fn sanitize_percent(value: f64) -> f64 {
    sanitize_non_negative(value).min(MAX_PERCENT)
}

/// `part` as a percentage of `whole`; `0.0` when `whole` is not positive.
pub fn percent_of(part: f64, whole: f64) -> f64 {
    let part = sanitize_non_negative(part);
    let whole = sanitize_non_negative(whole);
    if whole > 0.0 {
        sanitize_non_negative(part / whole * 100.0)
    } else {
        0.0
    }
}

/// Format a percentage with one decimal place, e.g. `12.5%`.
pub fn format_percent(value: f64) -> String {
    format!("{:.1}%", sanitize_non_negative(value))
}

/// Format a signed currency amount with two decimals and an explicit
/// sign, e.g. `+12.50` or `-3.25`. Non-finite values render as `+0.00`.
pub fn format_signed_amount(value: f64) -> String {
    let value = if value.is_finite() { value } else { 0.0 };
    format!("{value:+.2}")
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

    fn healthy_metrics() -> RiskMetrics {
        RiskMetrics {
            equity: 10_000.0,
            peak_equity: 10_000.0,
            day_start_equity: 10_000.0,
            exposed_notional: 1_000.0,
            open_positions: 1,
        }
    }

    #[test]
    fn fresh_panel_is_safe_and_tradeable() {
        let panel = RiskPanelState::new();
        assert_eq!(panel.level(), RiskLevel::Safe);
        assert!(panel.can_trade());
        assert!(panel.warnings().is_empty());
        assert_eq!(panel.gauges().len(), 4);
        assert_eq!(panel.update_count, 0);
    }

    #[test]
    fn healthy_metrics_stay_safe() {
        let mut panel = RiskPanelState::new();
        panel.update_metrics(healthy_metrics());
        assert_eq!(panel.level(), RiskLevel::Safe);
        assert!(panel.can_trade());
        assert_close(panel.metrics.exposure_pct(), 10.0);
        assert_close(panel.metrics.daily_loss_pct(), 0.0);
        assert_close(panel.metrics.drawdown_pct(), 0.0);
        assert_eq!(panel.update_count, 1);
    }

    #[test]
    fn approaching_daily_loss_limit_warns_then_breaches() {
        let mut panel = RiskPanelState::new();
        let mut metrics = healthy_metrics();
        // 1.9% daily loss against a 2.0% limit is 95% utilised.
        metrics.equity = 9_810.0;
        panel.update_metrics(metrics);
        assert_eq!(panel.level(), RiskLevel::Warning);
        assert!(panel.can_trade());
        assert_eq!(panel.warnings().len(), 1);

        // 2.5% daily loss exceeds the limit outright.
        metrics.equity = 9_750.0;
        panel.update_metrics(metrics);
        assert_eq!(panel.level(), RiskLevel::Breach);
        assert!(panel.is_breached());
        assert!(!panel.can_trade());
    }

    #[test]
    fn kill_switch_blocks_trading_regardless_of_gauges() {
        let mut panel = RiskPanelState::new();
        panel.update_metrics(healthy_metrics());
        assert!(panel.toggle_kill_switch());
        assert_eq!(panel.level(), RiskLevel::Breach);
        assert!(!panel.can_trade());
        assert!(panel
            .warnings()
            .iter()
            .any(|warning| warning.contains("Kill switch")));
        assert!(!panel.toggle_kill_switch());
        assert!(panel.can_trade());
    }

    #[test]
    fn invalid_inputs_are_sanitised_not_panicking() {
        let mut panel = RiskPanelState::with_limits(RiskLimits {
            max_exposure_pct: f64::NAN,
            max_daily_loss_pct: -5.0,
            max_drawdown_pct: f64::INFINITY,
            max_open_positions: 0,
        });
        assert!(!panel.limits.any_enabled());
        panel.update_metrics(RiskMetrics {
            equity: f64::NAN,
            peak_equity: -100.0,
            day_start_equity: 0.0,
            exposed_notional: f64::INFINITY,
            open_positions: 3,
        });
        assert_eq!(panel.level(), RiskLevel::Safe);
        assert_close(panel.metrics.exposure_pct(), 0.0);
        assert_close(panel.metrics.daily_loss_pct(), 0.0);
        assert_close(panel.metrics.drawdown_pct(), 0.0);
        assert_eq!(panel.summary_lines().len(), 5);
    }

    #[test]
    fn gauge_fraction_clamps_bar_but_keeps_raw_value() {
        let gauge = RiskGauge::new("Exposure", 75.0, 50.0);
        assert_close(gauge.fraction, 1.5);
        assert_close(gauge.bar_fraction, 1.0);
        assert_close(gauge.headroom(), 0.0);
        assert_eq!(gauge.level, RiskLevel::Breach);

        let disabled = RiskGauge::new("Exposure", 75.0, 0.0);
        assert!(!disabled.enabled);
        assert_eq!(disabled.level, RiskLevel::Safe);
        assert!(disabled.summary_line().contains("no limit set"));
    }

    #[test]
    fn position_count_saturates_at_both_ends() {
        let mut panel = RiskPanelState::new();
        panel.note_position_closed();
        assert_eq!(panel.metrics.open_positions, 0);
        panel.metrics.open_positions = u32::MAX;
        panel.note_position_opened();
        assert_eq!(panel.metrics.open_positions, u32::MAX);
        panel.reset_metrics();
        assert_eq!(panel.metrics.open_positions, 0);
        assert_eq!(panel.update_count, 0);
    }

    #[test]
    fn peak_equity_never_moves_downwards() {
        let mut panel = RiskPanelState::new();
        let mut metrics = healthy_metrics();
        metrics.equity = 12_000.0;
        metrics.peak_equity = 10_000.0;
        panel.update_metrics(metrics);
        assert_close(panel.metrics.peak_equity, 12_000.0);
        assert_close(panel.metrics.drawdown_pct(), 0.0);

        metrics.equity = 10_800.0;
        metrics.peak_equity = 10_800.0;
        panel.update_metrics(metrics);
        // 10% drawdown from the 12,000 peak meets the 10% limit.
        assert_close(panel.metrics.drawdown_pct(), 10.0);
        assert_eq!(panel.level(), RiskLevel::Breach);
    }

    #[test]
    fn formatting_helpers_handle_edge_values() {
        assert_eq!(format_percent(12.5), "12.5%");
        assert_eq!(format_percent(f64::NAN), "0.0%");
        assert_eq!(format_signed_amount(12.5), "+12.50");
        assert_eq!(format_signed_amount(-3.25), "-3.25");
        assert_eq!(format_signed_amount(f64::INFINITY), "+0.00");
        assert_eq!(RiskLevel::from_fraction(0.75), RiskLevel::Caution);
        assert_eq!(
            RiskLevel::Safe.worst(RiskLevel::Warning),
            RiskLevel::Warning
        );
    }
}
