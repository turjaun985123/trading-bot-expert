//! Risk badge state for the Trading Bot Expert GUI.
//!
//! Pure, standalone presentation logic for the small risk indicator shown
//! alongside the BTCUSDT 15m MA-crossover (fast 9 / slow 21) dashboard.
//! The badge has exactly three states, in increasing severity:
//!
//! * [`RiskBadgeState::Ok`] - every risk check passed; trading may proceed
//!   (subject to the rest of the application, which this module does not
//!   control).
//! * [`RiskBadgeState::Blocked`] - at least one soft limit or data-quality
//!   check failed; new trades must not be started until it clears.
//! * [`RiskBadgeState::Kill`] - the kill switch is engaged; trading is
//!   halted and stays halted until a human explicitly resets it.
//!
//! Evaluation is fail-closed: missing, stale, or non-finite risk data
//! blocks rather than passes. This module performs no network or file
//! I/O, holds no credentials, places no orders, and makes no claim about
//! profitability or accuracy. It only turns caller-supplied risk inputs
//! into a labelled badge the GUI can render.

/// Maximum number of characters kept in a custom badge label.
pub const MAX_LABEL_CHARS: usize = 32;

/// Default exposure ceiling: block at or above 80% of allowed exposure.
pub const DEFAULT_MAX_EXPOSURE_RATIO: f64 = 0.80;

/// Default drawdown ceiling: block at or above a 10% drawdown.
pub const DEFAULT_MAX_DRAWDOWN_RATIO: f64 = 0.10;

/// Default data staleness ceiling, in milliseconds (90 seconds).
pub const DEFAULT_STALE_AFTER_MS: u64 = 90_000;

/// The three risk badge states, ordered from least to most severe.
///
/// The derived ordering is meaningful: `Ok < Blocked < Kill`, so the
/// worst of several states is simply their maximum.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub enum RiskBadgeState {
    /// All risk checks passed.
    #[default]
    Ok,
    /// A soft limit or data-quality check failed; do not start trades.
    Blocked,
    /// Kill switch engaged; trading halted until manually reset.
    Kill,
}

impl RiskBadgeState {
    /// Full human-readable label, e.g. `"RISK BLOCKED"`.
    pub fn label(self) -> &'static str {
        match self {
            RiskBadgeState::Ok => "RISK OK",
            RiskBadgeState::Blocked => "RISK BLOCKED",
            RiskBadgeState::Kill => "KILL SWITCH",
        }
    }

    /// Compact label for narrow layouts, e.g. `"BLOCKED"`.
    pub fn short_label(self) -> &'static str {
        match self {
            RiskBadgeState::Ok => "OK",
            RiskBadgeState::Blocked => "BLOCKED",
            RiskBadgeState::Kill => "KILL",
        }
    }

    /// One-sentence explanation of what the state means for the operator.
    pub fn description(self) -> &'static str {
        match self {
            RiskBadgeState::Ok => "All risk checks passed.",
            RiskBadgeState::Blocked => "A risk limit or data check failed; new trades are blocked.",
            RiskBadgeState::Kill => "Kill switch engaged; trading is halted until manually reset.",
        }
    }

    /// Numeric severity: 0 for ok, 1 for blocked, 2 for kill.
    pub fn severity(self) -> u8 {
        match self {
            RiskBadgeState::Ok => 0,
            RiskBadgeState::Blocked => 1,
            RiskBadgeState::Kill => 2,
        }
    }

    /// True only for [`RiskBadgeState::Ok`].
    pub fn is_ok(self) -> bool {
        matches!(self, RiskBadgeState::Ok)
    }

    /// True only for [`RiskBadgeState::Blocked`].
    pub fn is_blocked(self) -> bool {
        matches!(self, RiskBadgeState::Blocked)
    }

    /// True only for [`RiskBadgeState::Kill`].
    pub fn is_kill(self) -> bool {
        matches!(self, RiskBadgeState::Kill)
    }

    /// Whether this state permits starting new trades.
    ///
    /// Only `Ok` permits it; both `Blocked` and `Kill` refuse.
    pub fn allows_trading(self) -> bool {
        self.is_ok()
    }

    /// Whether the operator should be drawn to this badge.
    pub fn requires_attention(self) -> bool {
        !self.is_ok()
    }

    /// Visual tone the GUI should render this state with.
    pub fn tone(self) -> RiskTone {
        match self {
            RiskBadgeState::Ok => RiskTone::Positive,
            RiskBadgeState::Blocked => RiskTone::Warning,
            RiskBadgeState::Kill => RiskTone::Danger,
        }
    }

    /// Single ASCII symbol reinforcing the state without relying on colour.
    pub fn symbol(self) -> &'static str {
        match self {
            RiskBadgeState::Ok => "v",
            RiskBadgeState::Blocked => "!",
            RiskBadgeState::Kill => "X",
        }
    }

    /// CSS-class suffix for this state, e.g. `"blocked"`.
    pub fn css_suffix(self) -> &'static str {
        match self {
            RiskBadgeState::Ok => "ok",
            RiskBadgeState::Blocked => "blocked",
            RiskBadgeState::Kill => "kill",
        }
    }

    /// The more severe of two states.
    pub fn worst(self, other: RiskBadgeState) -> RiskBadgeState {
        if other > self {
            other
        } else {
            self
        }
    }
}

/// Visual tone for a badge, independent of any concrete theme.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum RiskTone {
    /// Calm, everything is fine.
    #[default]
    Positive,
    /// Caution, something needs attention.
    Warning,
    /// Alarm, trading is halted.
    Danger,
}

impl RiskTone {
    /// Human-readable tone name.
    pub fn label(self) -> &'static str {
        match self {
            RiskTone::Positive => "positive",
            RiskTone::Warning => "warning",
            RiskTone::Danger => "danger",
        }
    }

    /// Suggested foreground/background accent colour for this tone.
    pub fn rgb(self) -> Rgb {
        match self {
            RiskTone::Positive => Rgb::new(31, 157, 85),
            RiskTone::Warning => Rgb::new(217, 144, 0),
            RiskTone::Danger => Rgb::new(204, 34, 34),
        }
    }
}

/// A plain 8-bit RGB colour the GUI can map into its own theme types.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Rgb {
    /// Red channel, 0-255.
    pub r: u8,
    /// Green channel, 0-255.
    pub g: u8,
    /// Blue channel, 0-255.
    pub b: u8,
}

impl Rgb {
    /// Build a colour from its three channels.
    pub fn new(r: u8, g: u8, b: u8) -> Rgb {
        Rgb { r, g, b }
    }

    /// Upper-case hex form such as `"#1F9D55"`.
    pub fn to_hex(self) -> String {
        format!("#{:02X}{:02X}{:02X}", self.r, self.g, self.b)
    }

    /// Relative luminance in `0.0..=1.0` (Rec. 709 coefficients).
    pub fn luminance(self) -> f64 {
        let weighted = 0.2126 * f64::from(self.r)
            + 0.7152 * f64::from(self.g)
            + 0.0722 * f64::from(self.b);
        (weighted / 255.0).clamp(0.0, 1.0)
    }

    /// True when the colour is dark enough to want light text on top.
    pub fn is_dark(self) -> bool {
        self.luminance() < 0.5
    }
}

/// A single reason contributing to a badge state.
///
/// Only [`RiskReason::KillSwitchEngaged`] maps to
/// [`RiskBadgeState::Kill`]; every other reason maps to
/// [`RiskBadgeState::Blocked`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RiskReason {
    /// The operator (or an automatic guard) engaged the kill switch.
    KillSwitchEngaged,
    /// The daily loss limit has been reached.
    DailyLossLimit,
    /// The maximum number of open positions has been reached.
    PositionLimit,
    /// Exposure is at or above the configured ceiling.
    ExposureLimit,
    /// Drawdown is at or above the configured ceiling.
    DrawdownLimit,
    /// Market data is missing or older than the staleness ceiling.
    StaleData,
    /// The data connection is down.
    Disconnected,
    /// Risk inputs contained non-finite or otherwise unusable values.
    InvalidRiskData,
    /// The operator manually blocked trading.
    ManualBlock,
}

impl RiskReason {
    /// Human-readable explanation of this reason.
    pub fn label(self) -> &'static str {
        match self {
            RiskReason::KillSwitchEngaged => "kill switch engaged",
            RiskReason::DailyLossLimit => "daily loss limit reached",
            RiskReason::PositionLimit => "position limit reached",
            RiskReason::ExposureLimit => "exposure limit reached",
            RiskReason::DrawdownLimit => "drawdown limit reached",
            RiskReason::StaleData => "market data is stale or missing",
            RiskReason::Disconnected => "data connection is down",
            RiskReason::InvalidRiskData => "risk data is invalid",
            RiskReason::ManualBlock => "trading blocked manually",
        }
    }

    /// Stable machine-readable code for logs and tests.
    pub fn code(self) -> &'static str {
        match self {
            RiskReason::KillSwitchEngaged => "kill_switch_engaged",
            RiskReason::DailyLossLimit => "daily_loss_limit",
            RiskReason::PositionLimit => "position_limit",
            RiskReason::ExposureLimit => "exposure_limit",
            RiskReason::DrawdownLimit => "drawdown_limit",
            RiskReason::StaleData => "stale_data",
            RiskReason::Disconnected => "disconnected",
            RiskReason::InvalidRiskData => "invalid_risk_data",
            RiskReason::ManualBlock => "manual_block",
        }
    }

    /// Badge state this reason alone would produce.
    pub fn state(self) -> RiskBadgeState {
        match self {
            RiskReason::KillSwitchEngaged => RiskBadgeState::Kill,
            _ => RiskBadgeState::Blocked,
        }
    }
}

/// Configurable ceilings used when evaluating risk inputs.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RiskThresholds {
    /// Block when exposure ratio is at or above this value.
    pub max_exposure_ratio: f64,
    /// Block when drawdown ratio is at or above this value.
    pub max_drawdown_ratio: f64,
    /// Block when data age exceeds this many milliseconds.
    pub stale_after_ms: u64,
}

impl Default for RiskThresholds {
    fn default() -> RiskThresholds {
        RiskThresholds {
            max_exposure_ratio: DEFAULT_MAX_EXPOSURE_RATIO,
            max_drawdown_ratio: DEFAULT_MAX_DRAWDOWN_RATIO,
            stale_after_ms: DEFAULT_STALE_AFTER_MS,
        }
    }
}

impl RiskThresholds {
    /// Thresholds with the documented defaults.
    pub fn new() -> RiskThresholds {
        RiskThresholds::default()
    }

    /// A copy with non-finite ratios replaced by defaults and finite
    /// ratios clamped into `0.01..=1.0`, so evaluation never compares
    /// against NaN or a meaningless ceiling.
    pub fn sanitized(self) -> RiskThresholds {
        RiskThresholds {
            max_exposure_ratio: sanitize_ratio(
                self.max_exposure_ratio,
                DEFAULT_MAX_EXPOSURE_RATIO,
            ),
            max_drawdown_ratio: sanitize_ratio(
                self.max_drawdown_ratio,
                DEFAULT_MAX_DRAWDOWN_RATIO,
            ),
            stale_after_ms: self.stale_after_ms,
        }
    }
}

/// Caller-supplied snapshot of everything the badge decision needs.
///
/// Ratios are fractions (`0.5` means 50%). All fields default to the
/// safest-looking value except `data_age_ms`, whose `None` default means
/// "unknown" and therefore blocks as stale (fail-closed).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct RiskInputs {
    /// Kill switch currently engaged.
    pub kill_switch_engaged: bool,
    /// Operator has manually blocked trading.
    pub manual_block: bool,
    /// Daily loss limit already reached.
    pub daily_loss_limit_hit: bool,
    /// Data connection currently down.
    pub disconnected: bool,
    /// Age of the newest market data, or `None` if unknown.
    pub data_age_ms: Option<u64>,
    /// Current exposure as a fraction of the allowed maximum.
    pub exposure_ratio: f64,
    /// Current drawdown as a fraction (0.10 means 10%).
    pub drawdown_ratio: f64,
    /// Number of currently open positions.
    pub open_positions: u32,
    /// Maximum permitted open positions; `0` disables the check.
    pub max_positions: u32,
}

impl RiskInputs {
    /// Inputs describing a healthy, freshly connected session.
    pub fn healthy() -> RiskInputs {
        RiskInputs {
            data_age_ms: Some(0),
            ..RiskInputs::default()
        }
    }

    /// True when a position cap is configured and already reached.
    pub fn position_limit_hit(self) -> bool {
        self.max_positions > 0 && self.open_positions >= self.max_positions
    }

    /// True when either ratio is NaN or infinite.
    pub fn has_invalid_ratios(self) -> bool {
        !self.exposure_ratio.is_finite() || !self.drawdown_ratio.is_finite()
    }
}

/// A fully evaluated badge: state, display label, detail, and reasons.
#[derive(Debug, Clone, PartialEq)]
pub struct RiskBadge {
    /// The badge state.
    pub state: RiskBadgeState,
    /// Display label; the state default unless customised.
    pub label: String,
    /// Detail line explaining the state to the operator.
    pub detail: String,
    /// Reasons behind the state, worst first, without duplicates.
    /// Empty exactly when the state is [`RiskBadgeState::Ok`].
    pub reasons: Vec<RiskReason>,
}

impl Default for RiskBadge {
    fn default() -> RiskBadge {
        RiskBadge::new(RiskBadgeState::Ok)
    }
}

impl RiskBadge {
    /// A badge for `state` with the default label and detail.
    pub fn new(state: RiskBadgeState) -> RiskBadge {
        RiskBadge {
            state,
            label: state.label().to_string(),
            detail: state.description().to_string(),
            reasons: Vec::new(),
        }
    }

    /// A badge built from reasons: the state is the worst reason's state,
    /// or `Ok` when there are no reasons. Duplicates are dropped while
    /// preserving first-seen order.
    pub fn from_reasons(reasons: &[RiskReason]) -> RiskBadge {
        let mut unique: Vec<RiskReason> = Vec::new();
        for reason in reasons {
            if !unique.contains(reason) {
                unique.push(*reason);
            }
        }
        let state = unique
            .iter()
            .fold(RiskBadgeState::Ok, |worst, reason| worst.worst(reason.state()));
        let detail = if unique.is_empty() {
            RiskBadgeState::Ok.description().to_string()
        } else {
            unique
                .iter()
                .map(|reason| reason.label())
                .collect::<Vec<&str>>()
                .join("; ")
        };
        RiskBadge {
            state,
            label: state.label().to_string(),
            detail,
            reasons: unique,
        }
    }

    /// Evaluate risk inputs against thresholds into a badge.
    ///
    /// Checks run worst-first and every failing check contributes a
    /// reason, so the detail line can list all problems at once.
    pub fn evaluate(inputs: RiskInputs, thresholds: RiskThresholds) -> RiskBadge {
        let limits = thresholds.sanitized();
        let mut reasons: Vec<RiskReason> = Vec::new();
        if inputs.kill_switch_engaged {
            reasons.push(RiskReason::KillSwitchEngaged);
        }
        if inputs.has_invalid_ratios() {
            reasons.push(RiskReason::InvalidRiskData);
        } else {
            if inputs.exposure_ratio >= limits.max_exposure_ratio {
                reasons.push(RiskReason::ExposureLimit);
            }
            if inputs.drawdown_ratio >= limits.max_drawdown_ratio {
                reasons.push(RiskReason::DrawdownLimit);
            }
        }
        if inputs.daily_loss_limit_hit {
            reasons.push(RiskReason::DailyLossLimit);
        }
        if inputs.position_limit_hit() {
            reasons.push(RiskReason::PositionLimit);
        }
        match inputs.data_age_ms {
            Some(age_ms) if age_ms <= limits.stale_after_ms => {}
            _ => reasons.push(RiskReason::StaleData),
        }
        if inputs.disconnected {
            reasons.push(RiskReason::Disconnected);
        }
        if inputs.manual_block {
            reasons.push(RiskReason::ManualBlock);
        }
        RiskBadge::from_reasons(&reasons)
    }

    /// A copy with a custom label, sanitised and length-capped. An empty
    /// or whitespace-only label falls back to the state default.
    pub fn with_label(mut self, raw_label: &str) -> RiskBadge {
        self.label = sanitize_badge_label(raw_label, self.state.label());
        self
    }

    /// A copy escalated to at least `state`, recording `reason`.
    ///
    /// Escalation never lowers severity and never duplicates a reason.
    pub fn escalated(mut self, state: RiskBadgeState, reason: RiskReason) -> RiskBadge {
        let target = self.state.worst(state).worst(reason.state());
        if target != self.state {
            self.state = target;
            self.label = sanitize_badge_label(&self.label, target.label());
            if self.label == RiskBadgeState::Ok.label()
                || self.label == RiskBadgeState::Blocked.label()
            {
                self.label = target.label().to_string();
            }
        }
        if !self.reasons.contains(&reason) {
            self.reasons.push(reason);
        }
        self.detail = self
            .reasons
            .iter()
            .map(|entry| entry.label())
            .collect::<Vec<&str>>()
            .join("; ");
        self
    }

    /// True when the badge state is ok.
    pub fn is_ok(&self) -> bool {
        self.state.is_ok()
    }

    /// True when the badge state is blocked.
    pub fn is_blocked(&self) -> bool {
        self.state.is_blocked()
    }

    /// True when the badge state is kill.
    pub fn is_kill(&self) -> bool {
        self.state.is_kill()
    }

    /// Whether this badge permits starting new trades.
    pub fn allows_trading(&self) -> bool {
        self.state.allows_trading()
    }

    /// Number of distinct reasons behind this badge.
    pub fn reason_count(&self) -> usize {
        self.reasons.len()
    }

    /// True when there are no reasons (the ok badge).
    pub fn is_empty(&self) -> bool {
        self.reasons.is_empty()
    }

    /// True when `reason` is among this badge's reasons.
    pub fn has_reason(&self, reason: RiskReason) -> bool {
        self.reasons.contains(&reason)
    }

    /// The first (worst-ordered) reason, if any.
    pub fn primary_reason(&self) -> Option<RiskReason> {
        self.reasons.first().copied()
    }

    /// One-line summary such as `"RISK BLOCKED: market data is stale..."`.
    pub fn summary(&self) -> String {
        format!("{}: {}", self.label, self.detail)
    }

    /// Accessible name for screen readers, state first.
    pub fn aria_label(&self) -> String {
        format!("Risk status {}, {}", self.state.short_label(), self.detail)
    }

    /// Full CSS class string, e.g. `"risk-badge risk-badge--blocked"`.
    pub fn css_class(&self) -> String {
        format!("risk-badge risk-badge--{}", self.state.css_suffix())
    }

    /// Accent colour for this badge's tone.
    pub fn accent_rgb(&self) -> Rgb {
        self.state.tone().rgb()
    }
}

/// Evaluate risk inputs into a badge; free-function form of
/// [`RiskBadge::evaluate`].
pub fn evaluate_risk_badge(inputs: RiskInputs, thresholds: RiskThresholds) -> RiskBadge {
    RiskBadge::evaluate(inputs, thresholds)
}

/// Worst state in a slice, or `Ok` for an empty slice.
pub fn worst_state(states: &[RiskBadgeState]) -> RiskBadgeState {
    states.iter().fold(RiskBadgeState::Ok, |worst, state| worst.worst(*state))
}

/// Sanitise a custom badge label: collapse runs of whitespace to single
/// spaces, trim, cap at [`MAX_LABEL_CHARS`] characters, and fall back to
/// `fallback` when nothing usable remains.
pub fn sanitize_badge_label(raw: &str, fallback: &str) -> String {
    let collapsed = raw.split_whitespace().collect::<Vec<&str>>().join(" ");
    if collapsed.is_empty() {
        return fallback.to_string();
    }
    collapsed.chars().take(MAX_LABEL_CHARS).collect()
}

/// Replace a non-finite ratio with `fallback`; clamp finite values into
/// `0.01..=1.0` so a threshold is never zero, negative, or above 100%.
pub fn sanitize_ratio(value: f64, fallback: f64) -> f64 {
    if value.is_finite() {
        value.clamp(0.01, 1.0)
    } else if fallback.is_finite() {
        fallback.clamp(0.01, 1.0)
    } else {
        1.0
    }
}

/// Stateful badge holder with a latching kill switch.
///
/// Once an update produces [`RiskBadgeState::Kill`], the badge stays at
/// kill on every later update - even if the inputs recover - until
/// [`RiskBadgeMachine::reset_kill`] is called with explicit confirmation.
/// After a reset the badge sits at blocked until the next fresh update,
/// so trading never silently resumes on stale information.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct RiskBadgeMachine {
    /// The badge as of the last update (or reset).
    pub current: RiskBadge,
    /// True while a kill is latched awaiting manual reset.
    pub kill_latched: bool,
    /// How many updates have been applied.
    pub evaluation_count: u64,
    /// How many times the displayed state has changed.
    pub transition_count: u64,
}

impl RiskBadgeMachine {
    /// A machine showing the ok badge, nothing latched.
    pub fn new() -> RiskBadgeMachine {
        RiskBadgeMachine::default()
    }

    /// Apply fresh inputs and return the resulting state.
    ///
    /// A latched kill overrides the fresh evaluation entirely.
    pub fn update(&mut self, inputs: RiskInputs, thresholds: RiskThresholds) -> RiskBadgeState {
        self.evaluation_count = self.evaluation_count.saturating_add(1);
        let next = if self.kill_latched {
            RiskBadge::from_reasons(&[RiskReason::KillSwitchEngaged])
        } else {
            RiskBadge::evaluate(inputs, thresholds)
        };
        if next.state.is_kill() {
            self.kill_latched = true;
        }
        if next.state != self.current.state {
            self.transition_count = self.transition_count.saturating_add(1);
        }
        self.current = next;
        self.current.state
    }

    /// Manually reset a latched kill switch.
    ///
    /// Returns `false` without changing anything when nothing is latched
    /// or `confirmed` is false. On success the badge becomes blocked
    /// (awaiting a fresh risk check) and `true` is returned.
    pub fn reset_kill(&mut self, confirmed: bool) -> bool {
        if !self.kill_latched || !confirmed {
            return false;
        }
        self.kill_latched = false;
        let mut badge = RiskBadge::from_reasons(&[RiskReason::ManualBlock]);
        badge.detail = "kill switch reset; awaiting fresh risk check".to_string();
        if badge.state != self.current.state {
            self.transition_count = self.transition_count.saturating_add(1);
        }
        self.current = badge;
        true
    }

    /// Current badge state.
    pub fn state(&self) -> RiskBadgeState {
        self.current.state
    }

    /// Whether trading may start under the current badge.
    pub fn allows_trading(&self) -> bool {
        self.current.allows_trading()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn healthy_inputs_produce_ok_badge_with_label() {
        let badge = evaluate_risk_badge(RiskInputs::healthy(), RiskThresholds::default());
        assert!(badge.is_ok());
        assert!(badge.allows_trading());
        assert!(badge.is_empty());
        assert_eq!(badge.label, "RISK OK");
        assert_eq!(badge.primary_reason(), None);
        assert_eq!(badge.css_class(), "risk-badge risk-badge--ok");
    }

    #[test]
    fn kill_switch_dominates_every_other_reason() {
        let inputs = RiskInputs {
            kill_switch_engaged: true,
            daily_loss_limit_hit: true,
            disconnected: true,
            ..RiskInputs::healthy()
        };
        let badge = RiskBadge::evaluate(inputs, RiskThresholds::default());
        assert!(badge.is_kill());
        assert!(!badge.allows_trading());
        assert_eq!(badge.label, "KILL SWITCH");
        assert_eq!(badge.primary_reason(), Some(RiskReason::KillSwitchEngaged));
        assert!(badge.has_reason(RiskReason::DailyLossLimit));
        assert_eq!(badge.reason_count(), 3);
    }

    #[test]
    fn soft_limits_block_without_killing() {
        let inputs = RiskInputs {
            exposure_ratio: 0.95,
            open_positions: 3,
            max_positions: 3,
            ..RiskInputs::healthy()
        };
        let badge = RiskBadge::evaluate(inputs, RiskThresholds::default());
        assert!(badge.is_blocked());
        assert!(badge.has_reason(RiskReason::ExposureLimit));
        assert!(badge.has_reason(RiskReason::PositionLimit));
        assert_eq!(badge.state.short_label(), "BLOCKED");
        assert!(badge.summary().starts_with("RISK BLOCKED: "));
    }

    #[test]
    fn missing_or_stale_data_fails_closed() {
        let unknown = RiskBadge::evaluate(RiskInputs::default(), RiskThresholds::default());
        assert!(unknown.is_blocked());
        assert!(unknown.has_reason(RiskReason::StaleData));

        let stale = RiskInputs {
            data_age_ms: Some(DEFAULT_STALE_AFTER_MS + 1),
            ..RiskInputs::healthy()
        };
        let badge = RiskBadge::evaluate(stale, RiskThresholds::default());
        assert!(badge.has_reason(RiskReason::StaleData));

        let boundary = RiskInputs {
            data_age_ms: Some(DEFAULT_STALE_AFTER_MS),
            ..RiskInputs::healthy()
        };
        assert!(RiskBadge::evaluate(boundary, RiskThresholds::default()).is_ok());
    }

    #[test]
    fn non_finite_ratios_block_as_invalid_data() {
        for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            let inputs = RiskInputs {
                drawdown_ratio: bad,
                ..RiskInputs::healthy()
            };
            let badge = RiskBadge::evaluate(inputs, RiskThresholds::default());
            assert!(badge.is_blocked());
            assert!(badge.has_reason(RiskReason::InvalidRiskData));
        }
        let limits = RiskThresholds {
            max_exposure_ratio: f64::NAN,
            max_drawdown_ratio: 5.0,
            stale_after_ms: 1_000,
        }
        .sanitized();
        assert!((limits.max_exposure_ratio - DEFAULT_MAX_EXPOSURE_RATIO).abs() < 1e-9);
        assert!((limits.max_drawdown_ratio - 1.0).abs() < 1e-9);
    }

    #[test]
    fn state_ordering_and_worst_of_slice() {
        assert!(RiskBadgeState::Ok < RiskBadgeState::Blocked);
        assert!(RiskBadgeState::Blocked < RiskBadgeState::Kill);
        assert_eq!(worst_state(&[]), RiskBadgeState::Ok);
        assert_eq!(worst_state(&[RiskBadgeState::Ok, RiskBadgeState::Kill]), RiskBadgeState::Kill);
        assert_eq!(RiskBadgeState::Kill.severity(), 2);
        assert!(RiskBadgeState::Blocked.requires_attention());
        assert!(!RiskBadgeState::Ok.requires_attention());
    }

    #[test]
    fn custom_labels_are_sanitised_and_capped() {
        let badge = RiskBadge::new(RiskBadgeState::Blocked).with_label("  desk   hold  ");
        assert_eq!(badge.label, "desk hold");
        let fallback = RiskBadge::new(RiskBadgeState::Kill).with_label("   ");
        assert_eq!(fallback.label, "KILL SWITCH");
        let long = sanitize_badge_label(&"x".repeat(100), "fallback");
        assert_eq!(long.chars().count(), MAX_LABEL_CHARS);
    }

    #[test]
    fn escalation_never_lowers_severity_or_duplicates() {
        let badge = RiskBadge::new(RiskBadgeState::Ok)
            .escalated(RiskBadgeState::Blocked, RiskReason::ManualBlock)
            .escalated(RiskBadgeState::Ok, RiskReason::ManualBlock);
        assert!(badge.is_blocked());
        assert_eq!(badge.reason_count(), 1);
        let killed = badge.escalated(RiskBadgeState::Kill, RiskReason::KillSwitchEngaged);
        assert!(killed.is_kill());
        assert_eq!(killed.label, "KILL SWITCH");
    }

    #[test]
    fn kill_latches_until_confirmed_reset() {
        let mut machine = RiskBadgeMachine::new();
        let kill = RiskInputs {
            kill_switch_engaged: true,
            ..RiskInputs::healthy()
        };
        assert_eq!(machine.update(kill, RiskThresholds::default()), RiskBadgeState::Kill);
        // Inputs recover, but the latch holds.
        assert_eq!(
            machine.update(RiskInputs::healthy(), RiskThresholds::default()),
            RiskBadgeState::Kill
        );
        assert!(!machine.reset_kill(false));
        assert!(machine.kill_latched);
        assert!(machine.reset_kill(true));
        assert!(!machine.kill_latched);
        // Blocked until a fresh check passes; never straight back to ok.
        assert_eq!(machine.state(), RiskBadgeState::Blocked);
        assert!(!machine.allows_trading());
        assert_eq!(
            machine.update(RiskInputs::healthy(), RiskThresholds::default()),
            RiskBadgeState::Ok
        );
        assert!(machine.allows_trading());
        assert_eq!(machine.evaluation_count, 3);
        assert!(machine.transition_count >= 3);
    }

    #[test]
    fn tone_colours_and_aria_label_are_stable() {
        let badge = RiskBadge::from_reasons(&[RiskReason::Disconnected]);
        assert_eq!(badge.accent_rgb().to_hex(), "#D99000");
        assert_eq!(RiskTone::Danger.rgb().to_hex(), "#CC2222");
        assert!(Rgb::new(0, 0, 0).is_dark());
        assert!(!Rgb::new(255, 255, 255).is_dark());
        assert!(badge.aria_label().starts_with("Risk status BLOCKED, "));
        assert_eq!(RiskReason::Disconnected.code(), "disconnected");
    }
}
