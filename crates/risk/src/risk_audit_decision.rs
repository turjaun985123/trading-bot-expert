//! Risk decision audit records: stable formatting of allow / block outcomes.
//!
//! This module is pure logic. It performs no network or file I/O, holds no
//! credentials, and places no orders. A [`RiskAuditDecision`] captures one
//! risk-gate verdict (for example for `BTCUSDT` on a `15m` MA-crossover
//! signal) together with the reason it was allowed or blocked, and renders
//! that verdict in three deterministic shapes:
//!
//! * a pipe-delimited single line suitable for append-only audit logs,
//! * a short human-readable sentence for CLI / GUI display, and
//! * a JSON object (hand-escaped, standard library only) for tooling.
//!
//! Formatting is fail-closed and total: empty symbols, empty details,
//! non-finite metrics, control characters, and inconsistent allow/block
//! pairings are normalised rather than causing a panic. In particular, an
//! `Allow` outcome paired with a blocking reason is reported as `BLOCK`
//! (see [`RiskAuditDecision::effective_outcome`]), because an audit trail
//! must never present a blocked trade as approved.

use std::fmt;

/// Maximum number of characters kept from a normalised symbol.
pub const MAX_SYMBOL_LEN: usize = 24;

/// Maximum number of characters kept from a detail message when formatting.
pub const MAX_DETAIL_LEN: usize = 240;

/// Placeholder used when a symbol is empty after normalisation.
pub const UNKNOWN_SYMBOL: &str = "UNKNOWN";

/// Whether the risk gate allowed or blocked the evaluated action.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum AuditOutcome {
    /// The action passed every risk check that was evaluated.
    Allow,
    /// The action was refused by at least one risk check.
    #[default]
    Block,
}

impl AuditOutcome {
    /// Stable upper-case token used in audit lines and JSON.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Allow => "ALLOW",
            Self::Block => "BLOCK",
        }
    }

    /// Returns `true` when this outcome permits the action.
    pub fn is_allow(self) -> bool {
        matches!(self, Self::Allow)
    }

    /// Returns `true` when this outcome refuses the action.
    pub fn is_block(self) -> bool {
        matches!(self, Self::Block)
    }

    /// Parses an outcome token case-insensitively, ignoring surrounding
    /// whitespace. Returns `None` for anything unrecognised.
    pub fn parse(text: &str) -> Option<Self> {
        match text.trim().to_ascii_uppercase().as_str() {
            "ALLOW" | "ALLOWED" | "APPROVE" | "APPROVED" => Some(Self::Allow),
            "BLOCK" | "BLOCKED" | "DENY" | "DENIED" | "REJECT" | "REJECTED" => Some(Self::Block),
            _ => None,
        }
    }
}

impl fmt::Display for AuditOutcome {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let token = self.as_str();
        write!(f, "{token}")
    }
}

/// Machine-readable reason attached to a risk decision.
///
/// Every variant except [`AuditReasonCode::Approved`] is a blocking reason:
/// pairing one of them with [`AuditOutcome::Allow`] is inconsistent and is
/// treated as a block by the fail-closed formatting in this module.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum AuditReasonCode {
    /// All evaluated risk checks passed.
    Approved,
    /// Requested position size exceeded the configured cap.
    PositionSizeLimit,
    /// Daily loss limit was reached or would be breached.
    DailyLossLimit,
    /// Drawdown guard tripped.
    DrawdownLimit,
    /// A post-loss or post-trade cooldown is still active.
    CooldownActive,
    /// The kill switch is engaged.
    KillSwitchEngaged,
    /// Portfolio exposure cap was reached or would be breached.
    ExposureLimit,
    /// Requested leverage exceeded the configured cap.
    LeverageLimit,
    /// Available margin was insufficient.
    InsufficientMargin,
    /// Signal strength was below the configured threshold.
    SignalTooWeak,
    /// Inputs were missing, malformed, or non-finite.
    InvalidInput,
    /// The gate blocked for a reason it could not classify.
    #[default]
    Unknown,
}

/// Every reason code, in declaration order, for deterministic iteration.
pub const ALL_REASON_CODES: [AuditReasonCode; 12] = [
    AuditReasonCode::Approved,
    AuditReasonCode::PositionSizeLimit,
    AuditReasonCode::DailyLossLimit,
    AuditReasonCode::DrawdownLimit,
    AuditReasonCode::CooldownActive,
    AuditReasonCode::KillSwitchEngaged,
    AuditReasonCode::ExposureLimit,
    AuditReasonCode::LeverageLimit,
    AuditReasonCode::InsufficientMargin,
    AuditReasonCode::SignalTooWeak,
    AuditReasonCode::InvalidInput,
    AuditReasonCode::Unknown,
];

impl AuditReasonCode {
    /// Stable upper-snake-case token used in audit lines and JSON.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Approved => "APPROVED",
            Self::PositionSizeLimit => "POSITION_SIZE_LIMIT",
            Self::DailyLossLimit => "DAILY_LOSS_LIMIT",
            Self::DrawdownLimit => "DRAWDOWN_LIMIT",
            Self::CooldownActive => "COOLDOWN_ACTIVE",
            Self::KillSwitchEngaged => "KILL_SWITCH_ENGAGED",
            Self::ExposureLimit => "EXPOSURE_LIMIT",
            Self::LeverageLimit => "LEVERAGE_LIMIT",
            Self::InsufficientMargin => "INSUFFICIENT_MARGIN",
            Self::SignalTooWeak => "SIGNAL_TOO_WEAK",
            Self::InvalidInput => "INVALID_INPUT",
            Self::Unknown => "UNKNOWN",
        }
    }

    /// Short human-readable explanation of the reason.
    pub fn description(self) -> &'static str {
        match self {
            Self::Approved => "all risk checks passed",
            Self::PositionSizeLimit => "position size exceeds the configured cap",
            Self::DailyLossLimit => "daily loss limit reached",
            Self::DrawdownLimit => "drawdown guard tripped",
            Self::CooldownActive => "cooldown period is still active",
            Self::KillSwitchEngaged => "kill switch is engaged",
            Self::ExposureLimit => "exposure cap reached",
            Self::LeverageLimit => "leverage exceeds the configured cap",
            Self::InsufficientMargin => "insufficient available margin",
            Self::SignalTooWeak => "signal strength below threshold",
            Self::InvalidInput => "input was missing or malformed",
            Self::Unknown => "blocked for an unclassified reason",
        }
    }

    /// Returns `true` for every reason except [`AuditReasonCode::Approved`].
    pub fn is_blocking(self) -> bool {
        !matches!(self, Self::Approved)
    }

    /// Relative severity rank; higher is more severe. `Approved` is `0`.
    pub fn severity(self) -> u8 {
        match self {
            Self::Approved => 0,
            Self::SignalTooWeak => 1,
            Self::InvalidInput => 2,
            Self::CooldownActive => 3,
            Self::PositionSizeLimit => 4,
            Self::ExposureLimit => 5,
            Self::LeverageLimit => 6,
            Self::InsufficientMargin => 7,
            Self::DailyLossLimit => 8,
            Self::DrawdownLimit => 9,
            Self::KillSwitchEngaged => 10,
            Self::Unknown => 11,
        }
    }

    /// All reason codes in deterministic declaration order.
    pub fn all() -> &'static [Self] {
        &ALL_REASON_CODES
    }

    /// Parses a reason token case-insensitively. Spaces and hyphens are
    /// treated as underscores, so `"daily loss limit"` and
    /// `"DAILY-LOSS-LIMIT"` both parse. Returns `None` if unrecognised.
    pub fn parse(text: &str) -> Option<Self> {
        let normalised: String = text
            .trim()
            .chars()
            .map(|ch| match ch {
                ' ' | '-' => '_',
                other => other.to_ascii_uppercase(),
            })
            .collect();
        Self::all()
            .iter()
            .copied()
            .find(|code| code.as_str() == normalised.as_str())
    }
}

impl fmt::Display for AuditReasonCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let token = self.as_str();
        write!(f, "{token}")
    }
}

/// Normalises a symbol for audit output: trims, upper-cases, keeps only
/// alphanumeric characters plus `-`, `_`, and `/`, truncates to
/// [`MAX_SYMBOL_LEN`] characters, and substitutes [`UNKNOWN_SYMBOL`] when
/// nothing usable remains.
pub fn normalize_symbol(symbol: &str) -> String {
    let cleaned: String = symbol
        .trim()
        .chars()
        .filter(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | '/'))
        .map(|ch| ch.to_ascii_uppercase())
        .take(MAX_SYMBOL_LEN)
        .collect();
    if cleaned.is_empty() {
        UNKNOWN_SYMBOL.to_string()
    } else {
        cleaned
    }
}

/// Sanitises free text for a single audit line: pipe characters become `/`,
/// control characters (including newlines and tabs) become spaces, runs of
/// spaces collapse to one, and the result is truncated to
/// [`MAX_DETAIL_LEN`] characters with a trailing `...` when shortened.
pub fn sanitize_field(text: &str) -> String {
    let mut out = String::with_capacity(text.len().min(MAX_DETAIL_LEN));
    let mut last_was_space = true;
    for ch in text.chars() {
        let mapped = match ch {
            '|' => '/',
            c if c.is_control() => ' ',
            c => c,
        };
        if mapped == ' ' {
            if !last_was_space {
                out.push(' ');
            }
            last_was_space = true;
        } else {
            out.push(mapped);
            last_was_space = false;
        }
    }
    let trimmed = out.trim_end();
    if trimmed.chars().count() > MAX_DETAIL_LEN {
        let kept: String = trimmed.chars().take(MAX_DETAIL_LEN).collect();
        let kept = kept.trim_end();
        format!("{kept}...")
    } else {
        trimmed.to_string()
    }
}

/// Escapes a string for inclusion inside a JSON string literal. The
/// surrounding quotes are not added.
pub fn escape_json(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => {
                let code = c as u32;
                out.push_str(&format!("\\u{code:04x}"));
            }
            c => out.push(c),
        }
    }
    out
}

/// Formats an optional metric with four decimal places. Missing or
/// non-finite values render as `n/a`; negative zero renders as `0.0000`.
pub fn format_metric(value: Option<f64>) -> String {
    match value {
        Some(v) if v.is_finite() => {
            let v = if v == 0.0 { 0.0 } else { v };
            format!("{v:.4}")
        }
        _ => "n/a".to_string(),
    }
}

/// Formats an optional metric as a JSON number, or `null` when the value
/// is missing or non-finite (JSON has no NaN / infinity literals).
pub fn format_metric_json(value: Option<f64>) -> String {
    match value {
        Some(v) if v.is_finite() => {
            let v = if v == 0.0 { 0.0 } else { v };
            format!("{v:.4}")
        }
        _ => "null".to_string(),
    }
}

/// One risk-gate verdict, ready to be written to an audit trail.
///
/// `observed` and `limit` carry the metric that decided the verdict when
/// one exists (for example observed daily loss versus its limit); either
/// may be `None`, and non-finite values are rendered safely rather than
/// propagated into logs.
#[derive(Debug, Clone, PartialEq)]
pub struct RiskAuditDecision {
    /// Monotonic sequence number assigned by the caller or audit log.
    pub seq: u64,
    /// Decision time as milliseconds since the Unix epoch (caller-supplied;
    /// this module never reads a clock).
    pub timestamp_ms: i64,
    /// Normalised trading symbol, for example `BTCUSDT`.
    pub symbol: String,
    /// Outcome as recorded by the risk gate.
    pub outcome: AuditOutcome,
    /// Machine-readable reason for the outcome.
    pub reason: AuditReasonCode,
    /// Free-text detail; sanitised at formatting time.
    pub detail: String,
    /// Observed metric value that informed the decision, if any.
    pub observed: Option<f64>,
    /// Limit the observed metric was compared against, if any.
    pub limit: Option<f64>,
}

impl RiskAuditDecision {
    /// Builds a decision, normalising the symbol and substituting the
    /// reason description when `detail` is empty or all whitespace.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        seq: u64,
        timestamp_ms: i64,
        symbol: &str,
        outcome: AuditOutcome,
        reason: AuditReasonCode,
        detail: &str,
        observed: Option<f64>,
        limit: Option<f64>,
    ) -> Self {
        let trimmed = detail.trim();
        let detail = if trimmed.is_empty() {
            reason.description().to_string()
        } else {
            trimmed.to_string()
        };
        Self {
            seq,
            timestamp_ms,
            symbol: normalize_symbol(symbol),
            outcome,
            reason,
            detail,
            observed,
            limit,
        }
    }

    /// Builds an approved decision with reason
    /// [`AuditReasonCode::Approved`].
    pub fn allow(
        seq: u64,
        timestamp_ms: i64,
        symbol: &str,
        detail: &str,
        observed: Option<f64>,
        limit: Option<f64>,
    ) -> Self {
        Self::new(
            seq,
            timestamp_ms,
            symbol,
            AuditOutcome::Allow,
            AuditReasonCode::Approved,
            detail,
            observed,
            limit,
        )
    }

    /// Builds a blocked decision for the given blocking reason. Passing
    /// [`AuditReasonCode::Approved`] here is inconsistent and is flagged by
    /// [`RiskAuditDecision::consistency_warning`], but the outcome stays
    /// `Block` (fail-closed).
    pub fn block(
        seq: u64,
        timestamp_ms: i64,
        symbol: &str,
        reason: AuditReasonCode,
        detail: &str,
        observed: Option<f64>,
        limit: Option<f64>,
    ) -> Self {
        Self::new(
            seq,
            timestamp_ms,
            symbol,
            AuditOutcome::Block,
            reason,
            detail,
            observed,
            limit,
        )
    }

    /// Returns a copy with the observed / limit metrics replaced.
    pub fn with_metrics(mut self, observed: Option<f64>, limit: Option<f64>) -> Self {
        self.observed = observed;
        self.limit = limit;
        self
    }

    /// Returns `true` when outcome and reason agree: allow with
    /// `Approved`, or block with any blocking reason.
    pub fn is_consistent(&self) -> bool {
        match self.outcome {
            AuditOutcome::Allow => !self.reason.is_blocking(),
            AuditOutcome::Block => self.reason.is_blocking(),
        }
    }

    /// Explains an outcome/reason mismatch, or `None` when consistent.
    pub fn consistency_warning(&self) -> Option<&'static str> {
        match (self.outcome, self.reason.is_blocking()) {
            (AuditOutcome::Allow, true) => {
                Some("allow outcome paired with a blocking reason; treated as block")
            }
            (AuditOutcome::Block, false) => {
                Some("block outcome paired with approved reason; kept as block")
            }
            _ => None,
        }
    }

    /// The outcome audit output must present. Fail-closed: an `Allow`
    /// carrying a blocking reason is reported as `Block`; every other
    /// combination keeps its recorded outcome.
    pub fn effective_outcome(&self) -> AuditOutcome {
        if self.outcome.is_allow() && self.reason.is_blocking() {
            AuditOutcome::Block
        } else {
            self.outcome
        }
    }

    /// Returns `true` when the effective (fail-closed) outcome allows.
    pub fn is_allowed(&self) -> bool {
        self.effective_outcome().is_allow()
    }

    /// Returns `true` when the effective (fail-closed) outcome blocks.
    pub fn is_blocked(&self) -> bool {
        self.effective_outcome().is_block()
    }

    /// Stable pipe-delimited audit line. Field order never changes, the
    /// detail is sanitised so the line always occupies exactly one line,
    /// and `consistent` flags outcome/reason mismatches.
    ///
    /// Example shape: `seq=7|ts_ms=1700000000000|symbol=BTCUSDT|`
    /// `outcome=BLOCK|reason=DAILY_LOSS_LIMIT|observed=3.2500|`
    /// `limit=3.0000|consistent=true|detail=daily loss limit reached`
    pub fn format_line(&self) -> String {
        let seq = self.seq;
        let ts_ms = self.timestamp_ms;
        let symbol = &self.symbol;
        let outcome = self.effective_outcome().as_str();
        let reason = self.reason.as_str();
        let observed = format_metric(self.observed);
        let limit = format_metric(self.limit);
        let consistent = self.is_consistent();
        let detail = sanitize_field(&self.detail);
        format!(
            "seq={seq}|ts_ms={ts_ms}|symbol={symbol}|outcome={outcome}|reason={reason}|\
             observed={observed}|limit={limit}|consistent={consistent}|detail={detail}"
        )
    }

    /// Short human-readable rendering for CLI / GUI display, for example
    /// `[BLOCK] BTCUSDT DAILY_LOSS_LIMIT: daily loss limit reached`
    /// followed by `(observed 3.2500, limit 3.0000)`.
    /// The metric parenthetical is omitted when neither metric is present.
    pub fn format_human(&self) -> String {
        let outcome = self.effective_outcome().as_str();
        let symbol = &self.symbol;
        let reason = self.reason.as_str();
        let detail = sanitize_field(&self.detail);
        let base = format!("[{outcome}] {symbol} {reason}: {detail}");
        let with_metrics = if self.observed.is_some() || self.limit.is_some() {
            let observed = format_metric(self.observed);
            let limit = format_metric(self.limit);
            format!("{base} (observed {observed}, limit {limit})")
        } else {
            base
        };
        match self.consistency_warning() {
            Some(warning) => format!("{with_metrics} [warning: {warning}]"),
            None => with_metrics,
        }
    }

    /// JSON object rendering with hand-escaped strings. Missing or
    /// non-finite metrics become `null`; `outcome` is the fail-closed
    /// effective outcome and `recorded_outcome` preserves the original.
    pub fn format_json(&self) -> String {
        let seq = self.seq;
        let ts_ms = self.timestamp_ms;
        let symbol = escape_json(&self.symbol);
        let outcome = self.effective_outcome().as_str();
        let recorded = self.outcome.as_str();
        let reason = self.reason.as_str();
        let severity = self.reason.severity();
        let observed = format_metric_json(self.observed);
        let limit = format_metric_json(self.limit);
        let consistent = self.is_consistent();
        let detail = escape_json(&sanitize_field(&self.detail));
        format!(
            "{{\"seq\":{seq},\"ts_ms\":{ts_ms},\"symbol\":\"{symbol}\",\
             \"outcome\":\"{outcome}\",\"recorded_outcome\":\"{recorded}\",\
             \"reason\":\"{reason}\",\"severity\":{severity},\
             \"observed\":{observed},\"limit\":{limit},\
             \"consistent\":{consistent},\"detail\":\"{detail}\"}}"
        )
    }
}

impl fmt::Display for RiskAuditDecision {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let line = self.format_human();
        write!(f, "{line}")
    }
}

/// An ordered, in-memory collection of audit decisions.
///
/// The log only accumulates and summarises; persisting it is the caller's
/// job, which keeps this module free of file I/O.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RiskAuditLog {
    /// Decisions in the order they were recorded.
    pub entries: Vec<RiskAuditDecision>,
}

impl RiskAuditLog {
    /// Creates an empty log.
    pub fn new() -> Self {
        Self::default()
    }

    /// Appends an existing decision, keeping its sequence number.
    pub fn push(&mut self, decision: RiskAuditDecision) {
        self.entries.push(decision);
    }

    /// Records a new decision, assigning the next sequence number
    /// (saturating at `u64::MAX` rather than overflowing), and returns
    /// that sequence number.
    #[allow(clippy::too_many_arguments)]
    pub fn record(
        &mut self,
        timestamp_ms: i64,
        symbol: &str,
        outcome: AuditOutcome,
        reason: AuditReasonCode,
        detail: &str,
        observed: Option<f64>,
        limit: Option<f64>,
    ) -> u64 {
        let seq = self.next_seq();
        self.entries.push(RiskAuditDecision::new(
            seq,
            timestamp_ms,
            symbol,
            outcome,
            reason,
            detail,
            observed,
            limit,
        ));
        seq
    }

    /// Sequence number the next recorded decision will receive: one past
    /// the largest existing sequence, or `1` for an empty log.
    pub fn next_seq(&self) -> u64 {
        self.entries
            .iter()
            .map(|entry| entry.seq)
            .max()
            .map_or(1, |max_seq| max_seq.saturating_add(1))
    }

    /// Number of recorded decisions.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Returns `true` when no decisions have been recorded.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Count of decisions whose effective outcome is allow.
    pub fn allow_count(&self) -> usize {
        self.entries
            .iter()
            .filter(|entry| entry.is_allowed())
            .count()
    }

    /// Count of decisions whose effective outcome is block.
    pub fn block_count(&self) -> usize {
        self.entries
            .iter()
            .filter(|entry| entry.is_blocked())
            .count()
    }

    /// Fraction of decisions that blocked, in `0.0..=1.0`. An empty log
    /// yields `0.0` rather than NaN.
    pub fn block_rate(&self) -> f64 {
        if self.entries.is_empty() {
            0.0
        } else {
            self.block_count() as f64 / self.entries.len() as f64
        }
    }

    /// Count of decisions carrying the given reason code.
    pub fn count_reason(&self, reason: AuditReasonCode) -> usize {
        self.entries
            .iter()
            .filter(|entry| entry.reason == reason)
            .count()
    }

    /// Per-reason counts in deterministic declaration order, including
    /// zero counts, so summaries have a stable shape.
    pub fn counts_by_reason(&self) -> Vec<(AuditReasonCode, usize)> {
        AuditReasonCode::all()
            .iter()
            .copied()
            .map(|code| (code, self.count_reason(code)))
            .collect()
    }

    /// The most frequent blocking reason and its count. Ties resolve to
    /// the more severe reason, then to declaration order. Returns `None`
    /// when nothing has blocked.
    pub fn most_common_block_reason(&self) -> Option<(AuditReasonCode, usize)> {
        let mut best: Option<(AuditReasonCode, usize)> = None;
        for (code, count) in self.counts_by_reason() {
            if count == 0 || !code.is_blocking() {
                continue;
            }
            let replace = match best {
                None => true,
                Some((best_code, best_count)) => {
                    count > best_count
                        || (count == best_count && code.severity() > best_code.severity())
                }
            };
            if replace {
                best = Some((code, count));
            }
        }
        best
    }

    /// The most recent blocked decision, if any.
    pub fn last_block(&self) -> Option<&RiskAuditDecision> {
        self.entries.iter().rev().find(|entry| entry.is_blocked())
    }

    /// All blocked decisions, in recording order.
    pub fn blocks(&self) -> Vec<&RiskAuditDecision> {
        self.entries
            .iter()
            .filter(|entry| entry.is_blocked())
            .collect()
    }

    /// All allowed decisions, in recording order.
    pub fn allows(&self) -> Vec<&RiskAuditDecision> {
        self.entries
            .iter()
            .filter(|entry| entry.is_allowed())
            .collect()
    }

    /// Every decision as a pipe-delimited audit line, joined by newlines.
    /// An empty log yields an empty string.
    pub fn format_lines(&self) -> String {
        self.entries
            .iter()
            .map(|entry| entry.format_line())
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// Every decision as a JSON array of objects. An empty log yields
    /// `[]`.
    pub fn format_json_array(&self) -> String {
        let items: Vec<String> = self
            .entries
            .iter()
            .map(|entry| entry.format_json())
            .collect();
        let joined = items.join(",");
        format!("[{joined}]")
    }

    /// One-line summary, for example
    /// `decisions=4 allow=3 block=1 block_rate=0.2500 top_block_reason=DAILY_LOSS_LIMIT`.
    /// `top_block_reason` is `none` when nothing has blocked.
    pub fn format_summary(&self) -> String {
        let total = self.len();
        let allow = self.allow_count();
        let block = self.block_count();
        let rate = self.block_rate();
        let top = match self.most_common_block_reason() {
            Some((code, _count)) => code.as_str(),
            None => "none",
        };
        format!(
            "decisions={total} allow={allow} block={block} \
             block_rate={rate:.4} top_block_reason={top}"
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_allow() -> RiskAuditDecision {
        RiskAuditDecision::allow(
            1,
            1_700_000_000_000,
            "btcusdt",
            "MA crossover confirmed on 15m",
            Some(0.5),
            Some(1.0),
        )
    }

    fn sample_block() -> RiskAuditDecision {
        RiskAuditDecision::block(
            2,
            1_700_000_900_000,
            "BTCUSDT",
            AuditReasonCode::DailyLossLimit,
            "daily loss limit reached",
            Some(3.25),
            Some(3.0),
        )
    }

    #[test]
    fn allow_decision_formats_in_all_shapes() {
        let decision = sample_allow();
        assert!(decision.is_allowed());
        assert!(decision.is_consistent());
        assert_eq!(decision.symbol, "BTCUSDT");

        let line = decision.format_line();
        assert!(line.contains("seq=1"));
        assert!(line.contains("symbol=BTCUSDT"));
        assert!(line.contains("outcome=ALLOW"));
        assert!(line.contains("reason=APPROVED"));
        assert!(line.contains("observed=0.5000"));
        assert!(line.contains("consistent=true"));
        assert!(!line.contains('\n'));

        let human = decision.format_human();
        assert!(human.starts_with("[ALLOW] BTCUSDT APPROVED:"));
        assert!(human.contains("observed 0.5000, limit 1.0000"));

        let json = decision.format_json();
        assert!(json.contains("\"outcome\":\"ALLOW\""));
        assert!(json.contains("\"reason\":\"APPROVED\""));
        assert!(json.contains("\"observed\":0.5000"));
    }

    #[test]
    fn block_decision_escapes_detail_in_line_and_json() {
        let decision = RiskAuditDecision::block(
            3,
            1_700_001_000_000,
            "BTCUSDT",
            AuditReasonCode::KillSwitchEngaged,
            "halt | now\n\"quoted\" \\ path",
            None,
            None,
        );
        assert!(decision.is_blocked());

        let line = decision.format_line();
        assert!(line.contains("outcome=BLOCK"));
        assert!(line.contains("reason=KILL_SWITCH_ENGAGED"));
        assert!(line.contains("halt / now"));
        assert!(!line.contains('\n'));
        // Exactly the eight field separators remain; the detail pipe is gone.
        assert_eq!(line.matches('|').count(), 8);

        let json = decision.format_json();
        assert!(json.contains("\\\"quoted\\\""));
        assert!(json.contains("\\\\ path"));
        assert!(json.contains("\"observed\":null"));
        assert!(json.contains("\"severity\":10"));
    }

    #[test]
    fn allow_with_blocking_reason_fails_closed() {
        let decision = RiskAuditDecision::new(
            4,
            1_700_002_000_000,
            "BTCUSDT",
            AuditOutcome::Allow,
            AuditReasonCode::DrawdownLimit,
            "",
            Some(12.0),
            Some(10.0),
        );
        assert!(!decision.is_consistent());
        assert!(decision.consistency_warning().is_some());
        assert_eq!(decision.effective_outcome(), AuditOutcome::Block);
        assert!(decision.is_blocked());
        // Empty detail falls back to the reason description.
        assert_eq!(decision.detail, "drawdown guard tripped");

        let line = decision.format_line();
        assert!(line.contains("outcome=BLOCK"));
        assert!(line.contains("consistent=false"));

        let json = decision.format_json();
        assert!(json.contains("\"outcome\":\"BLOCK\""));
        assert!(json.contains("\"recorded_outcome\":\"ALLOW\""));

        let human = decision.format_human();
        assert!(human.starts_with("[BLOCK]"));
        assert!(human.contains("warning:"));
    }

    #[test]
    fn empty_and_malformed_inputs_are_normalised() {
        let decision = RiskAuditDecision::block(
            5,
            -1,
            "  ",
            AuditReasonCode::InvalidInput,
            "   ",
            Some(f64::NAN),
            Some(f64::INFINITY),
        );
        assert_eq!(decision.symbol, UNKNOWN_SYMBOL);
        assert_eq!(decision.detail, "input was missing or malformed");

        let line = decision.format_line();
        assert!(line.contains("observed=n/a"));
        assert!(line.contains("limit=n/a"));

        let json = decision.format_json();
        assert!(json.contains("\"observed\":null"));
        assert!(json.contains("\"limit\":null"));

        assert_eq!(normalize_symbol(" eth/usdt "), "ETH/USDT");
        assert_eq!(normalize_symbol("!!!"), UNKNOWN_SYMBOL);
        assert_eq!(format_metric(Some(-0.0)), "0.0000");
        assert_eq!(format_metric(None), "n/a");
    }

    #[test]
    fn outcome_and_reason_parsing_is_forgiving_but_strict() {
        assert_eq!(AuditOutcome::parse(" allow "), Some(AuditOutcome::Allow));
        assert_eq!(AuditOutcome::parse("REJECTED"), Some(AuditOutcome::Block));
        assert_eq!(AuditOutcome::parse("maybe"), None);
        assert_eq!(AuditOutcome::parse(""), None);

        assert_eq!(
            AuditReasonCode::parse("daily loss limit"),
            Some(AuditReasonCode::DailyLossLimit)
        );
        assert_eq!(
            AuditReasonCode::parse("KILL-SWITCH-ENGAGED"),
            Some(AuditReasonCode::KillSwitchEngaged)
        );
        assert_eq!(
            AuditReasonCode::parse("approved"),
            Some(AuditReasonCode::Approved)
        );
        assert_eq!(AuditReasonCode::parse("nope"), None);

        for code in AuditReasonCode::all() {
            assert_eq!(AuditReasonCode::parse(code.as_str()), Some(*code));
        }
        assert!(!AuditReasonCode::Approved.is_blocking());
        assert!(AuditReasonCode::Unknown.is_blocking());
    }

    #[test]
    fn audit_log_counts_rates_and_summary() {
        let mut log = RiskAuditLog::new();
        assert!(log.is_empty());
        assert_eq!(log.len(), 0);
        assert!((log.block_rate() - 0.0).abs() < 1e-9);
        assert_eq!(log.format_lines(), "");
        assert_eq!(log.format_json_array(), "[]");
        assert!(log.most_common_block_reason().is_none());
        assert!(log.last_block().is_none());

        log.push(sample_allow());
        log.push(sample_block());
        let recorded = log.record(
            1_700_001_800_000,
            "BTCUSDT",
            AuditOutcome::Block,
            AuditReasonCode::DailyLossLimit,
            "still over the daily loss limit",
            Some(3.4),
            Some(3.0),
        );
        assert_eq!(recorded, 3);
        log.record(
            1_700_002_700_000,
            "BTCUSDT",
            AuditOutcome::Allow,
            AuditReasonCode::Approved,
            "checks passed",
            None,
            None,
        );

        assert_eq!(log.len(), 4);
        assert_eq!(log.allow_count(), 2);
        assert_eq!(log.block_count(), 2);
        assert!((log.block_rate() - 0.5).abs() < 1e-9);
        assert_eq!(log.count_reason(AuditReasonCode::DailyLossLimit), 2);
        assert_eq!(log.count_reason(AuditReasonCode::Approved), 2);
        assert_eq!(log.counts_by_reason().len(), ALL_REASON_CODES.len());
        assert_eq!(
            log.most_common_block_reason(),
            Some((AuditReasonCode::DailyLossLimit, 2))
        );
        assert_eq!(log.blocks().len(), 2);
        assert_eq!(log.allows().len(), 2);
        assert_eq!(log.last_block().map(|entry| entry.seq), Some(3));
        assert_eq!(log.next_seq(), 5);

        let lines = log.format_lines();
        assert_eq!(lines.lines().count(), 4);
        let json = log.format_json_array();
        assert!(json.starts_with('['));
        assert!(json.ends_with(']'));
        assert!(json.contains("\"seq\":3"));

        let summary = log.format_summary();
        assert!(summary.contains("decisions=4"));
        assert!(summary.contains("allow=2"));
        assert!(summary.contains("block=2"));
        assert!(summary.contains("block_rate=0.5000"));
        assert!(summary.contains("top_block_reason=DAILY_LOSS_LIMIT"));
    }

    #[test]
    fn sanitize_and_escape_handle_control_characters() {
        assert_eq!(sanitize_field("a\t\tb\r\nc|d"), "a b c/d");
        assert_eq!(sanitize_field("  padded  "), "padded");
        assert_eq!(sanitize_field(""), "");

        let long = "x".repeat(MAX_DETAIL_LEN + 50);
        let sanitized = sanitize_field(&long);
        assert!(sanitized.ends_with("..."));
        assert_eq!(sanitized.chars().count(), MAX_DETAIL_LEN + 3);

        assert_eq!(escape_json("a\"b\\c\nd"), "a\\\"b\\\\c\\nd");
        assert_eq!(escape_json("\u{0001}"), "\\u0001");
        assert_eq!(escape_json("plain"), "plain");
    }

    #[test]
    fn most_common_block_reason_breaks_ties_by_severity() {
        let mut log = RiskAuditLog::new();
        log.push(RiskAuditDecision::block(
            1,
            0,
            "BTCUSDT",
            AuditReasonCode::CooldownActive,
            "cooling down",
            None,
            None,
        ));
        log.push(RiskAuditDecision::block(
            2,
            0,
            "BTCUSDT",
            AuditReasonCode::KillSwitchEngaged,
            "halted",
            None,
            None,
        ));
        assert_eq!(
            log.most_common_block_reason(),
            Some((AuditReasonCode::KillSwitchEngaged, 1))
        );
        // with_metrics replaces metrics without touching the verdict.
        let updated = sample_allow().with_metrics(Some(0.25), None);
        assert!(updated.is_allowed());
        assert!(updated.format_line().contains("observed=0.2500"));
        assert!(updated.format_line().contains("limit=n/a"));
    }
}
