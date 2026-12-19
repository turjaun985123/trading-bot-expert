//! Fetch status model for the GUI.
//!
//! Pure, standalone state for one market-data fetch lifecycle:
//! idle, fetching, ok, or error, together with requested / received /
//! failed counts, attempt totals, timestamps supplied by the caller,
//! a bounded transition history, and human-readable labels for display.
//!
//! This module performs no network or file I/O, holds no credentials,
//! and contains no endpoint URLs. It only models status that another
//! layer (which owns any actual fetching) reports into it. The default
//! context is the Step 3 owner gate: BTCUSDT on the 15m timeframe from
//! a testnet source; a source label claiming a live source is refused
//! and normalised back to testnet. No profit or accuracy claim is made
//! anywhere in the labels produced here.

use std::fmt;

/// Default symbol for the Step 3 owner gate.
pub const DEFAULT_SYMBOL: &str = "BTCUSDT";
/// Default timeframe for the Step 3 owner gate.
pub const DEFAULT_TIMEFRAME: &str = "15m";
/// Default (and only accepted) source label.
pub const DEFAULT_SOURCE: &str = "testnet";
/// Maximum number of transition events kept in the history.
pub const MAX_HISTORY: usize = 32;
/// Maximum characters kept from a caller-supplied message.
pub const MAX_MESSAGE_CHARS: usize = 160;
/// Maximum characters kept from a symbol, timeframe, or source label.
pub const MAX_LABEL_CHARS: usize = 32;

/// Phase of a single fetch lifecycle.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum FetchPhase {
    /// Nothing has been requested yet, or the model was reset.
    #[default]
    Idle,
    /// A fetch is currently in progress.
    Fetching,
    /// The most recent fetch finished successfully.
    Ok,
    /// The most recent fetch finished with an error.
    Error,
}

impl FetchPhase {
    /// Short stable machine-readable name, e.g. `"fetching"`.
    pub fn as_str(&self) -> &'static str {
        match self {
            FetchPhase::Idle => "idle",
            FetchPhase::Fetching => "fetching",
            FetchPhase::Ok => "ok",
            FetchPhase::Error => "error",
        }
    }

    /// Short human-readable label, e.g. `"Fetching"`.
    pub fn label(&self) -> &'static str {
        match self {
            FetchPhase::Idle => "Idle",
            FetchPhase::Fetching => "Fetching",
            FetchPhase::Ok => "OK",
            FetchPhase::Error => "Error",
        }
    }

    /// True only while a fetch is in progress.
    pub fn is_busy(&self) -> bool {
        matches!(self, FetchPhase::Fetching)
    }

    /// True when no fetch has been started (or after a reset).
    pub fn is_idle(&self) -> bool {
        matches!(self, FetchPhase::Idle)
    }

    /// True when the last fetch reached a final outcome (ok or error).
    pub fn is_terminal(&self) -> bool {
        matches!(self, FetchPhase::Ok | FetchPhase::Error)
    }

    /// True when a new fetch may be started from this phase.
    pub fn can_start(&self) -> bool {
        !self.is_busy()
    }
}

impl fmt::Display for FetchPhase {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

/// Coarse category of a fetch failure, used for labels and retry hints.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum FetchErrorKind {
    /// Transport-level failure (connection, DNS, and similar).
    Network,
    /// The fetch took too long and was abandoned.
    Timeout,
    /// The remote side answered with an error status.
    Http,
    /// Data arrived but could not be parsed or validated.
    Parse,
    /// The request was refused by policy (for example a live source).
    Refused,
    /// Anything else, or not yet classified.
    #[default]
    Unknown,
}

impl FetchErrorKind {
    /// Short stable machine-readable name, e.g. `"timeout"`.
    pub fn as_str(&self) -> &'static str {
        match self {
            FetchErrorKind::Network => "network",
            FetchErrorKind::Timeout => "timeout",
            FetchErrorKind::Http => "http",
            FetchErrorKind::Parse => "parse",
            FetchErrorKind::Refused => "refused",
            FetchErrorKind::Unknown => "unknown",
        }
    }

    /// Short human-readable label, e.g. `"Timed out"`.
    pub fn label(&self) -> &'static str {
        match self {
            FetchErrorKind::Network => "Network error",
            FetchErrorKind::Timeout => "Timed out",
            FetchErrorKind::Http => "Server error",
            FetchErrorKind::Parse => "Bad data",
            FetchErrorKind::Refused => "Refused",
            FetchErrorKind::Unknown => "Unknown error",
        }
    }

    /// Whether retrying the same fetch could plausibly succeed.
    ///
    /// Parse and policy-refusal failures are not retryable as-is: the
    /// data or the request itself must change first.
    pub fn is_retryable(&self) -> bool {
        matches!(
            self,
            FetchErrorKind::Network
                | FetchErrorKind::Timeout
                | FetchErrorKind::Http
                | FetchErrorKind::Unknown
        )
    }
}

impl fmt::Display for FetchErrorKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

/// Requested / received / failed item counts for one fetch.
///
/// Counts use saturating arithmetic throughout, so malformed or
/// adversarial caller input can never overflow or panic.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct FetchCounts {
    /// Items asked for (for example candles).
    pub requested: usize,
    /// Items received so far.
    pub received: usize,
    /// Items known to have failed or been dropped as invalid.
    pub failed: usize,
}

impl FetchCounts {
    /// Creates counts from raw values; no validation is needed because
    /// every derived value below is saturating or clamped.
    pub fn new(requested: usize, received: usize, failed: usize) -> Self {
        Self {
            requested,
            received,
            failed,
        }
    }

    /// Counts for a fetch that has just been requested.
    pub fn requested_only(requested: usize) -> Self {
        Self::new(requested, 0, 0)
    }

    /// Items accounted for either way: received plus failed.
    pub fn accounted(&self) -> usize {
        self.received.saturating_add(self.failed)
    }

    /// Items still outstanding; zero once received meets the request.
    pub fn remaining(&self) -> usize {
        self.requested.saturating_sub(self.accounted())
    }

    /// Items received beyond what was requested, if any.
    pub fn excess(&self) -> usize {
        self.received.saturating_sub(self.requested)
    }

    /// True when nothing was requested and nothing has arrived.
    pub fn is_empty(&self) -> bool {
        self.requested == 0 && self.received == 0 && self.failed == 0
    }

    /// True when a positive request has been fully accounted for.
    pub fn is_complete(&self) -> bool {
        self.requested > 0 && self.accounted() >= self.requested
    }

    /// Completion ratio in `0.0..=1.0`; zero when nothing was requested.
    pub fn completion_ratio(&self) -> f64 {
        if self.requested == 0 {
            return 0.0;
        }
        let ratio = self.accounted() as f64 / self.requested as f64;
        ratio.clamp(0.0, 1.0)
    }

    /// Completion as a whole percentage in `0..=100`.
    pub fn completion_percent(&self) -> u32 {
        (self.completion_ratio() * 100.0).round() as u32
    }

    /// Compact label such as `"42/100 candles"`, or `"42 candles"` when
    /// no positive request count is known.
    pub fn label(&self) -> String {
        if self.requested > 0 {
            format!("{}/{} candles", self.received, self.requested)
        } else {
            format!("{} candles", self.received)
        }
    }
}

/// One recorded phase transition, kept in the bounded history.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FetchEvent {
    /// Phase entered by this transition.
    pub phase: FetchPhase,
    /// Caller-supplied timestamp in milliseconds, if known.
    pub at_ms: Option<u64>,
    /// Counts snapshot at the moment of the transition.
    pub counts: FetchCounts,
    /// Sanitised message attached to the transition (may be empty).
    pub message: String,
}

impl FetchEvent {
    /// Creates an event, sanitising the message for display.
    pub fn new(phase: FetchPhase, at_ms: Option<u64>, counts: FetchCounts, message: &str) -> Self {
        Self {
            phase,
            at_ms,
            counts,
            message: sanitise_message(message),
        }
    }

    /// One-line label such as `"ok: 100/100 candles"`, with the message
    /// appended after a dash when present.
    pub fn label(&self) -> String {
        let base = format!("{}: {}", self.phase.as_str(), self.counts.label());
        if self.message.is_empty() {
            base
        } else {
            format!("{base} - {}", self.message)
        }
    }
}

/// Full fetch status model: phase, counts, totals, and labels.
///
/// State machine: `begin_fetch` moves idle/ok/error to fetching (and is
/// refused, returning `false`, while already fetching). `mark_progress`
/// only applies while fetching and never moves received backwards.
/// `finish_ok` / `finish_error` only apply while fetching, so a stray
/// or duplicated completion callback cannot double-count an attempt.
/// Every rejected call leaves the model unchanged and returns `false`;
/// nothing here panics on empty, short, or malformed input.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FetchStatus {
    /// Current phase.
    pub phase: FetchPhase,
    /// Symbol being fetched, normalised to upper case.
    pub symbol: String,
    /// Timeframe being fetched, for example `"15m"`.
    pub timeframe: String,
    /// Source label; a live source is refused and shown as testnet.
    pub source: String,
    /// Counts for the current or most recent fetch.
    pub counts: FetchCounts,
    /// Total fetches started since creation or the last full reset.
    pub attempts: u64,
    /// Total fetches finished successfully.
    pub successes: u64,
    /// Total fetches finished with an error.
    pub failures: u64,
    /// Category of the most recent error, if any.
    pub last_error_kind: Option<FetchErrorKind>,
    /// Sanitised message of the most recent error (empty if none).
    pub last_error_message: String,
    /// When the current or most recent fetch started, if known.
    pub started_at_ms: Option<u64>,
    /// When the most recent fetch finished, if known.
    pub finished_at_ms: Option<u64>,
    /// When the most recent successful fetch finished, if known.
    pub last_success_at_ms: Option<u64>,
    /// Bounded history of phase transitions, oldest first.
    pub history: Vec<FetchEvent>,
}

impl Default for FetchStatus {
    fn default() -> Self {
        Self::new(DEFAULT_SYMBOL, DEFAULT_TIMEFRAME, DEFAULT_SOURCE)
    }
}

impl FetchStatus {
    /// Creates an idle model for the given symbol, timeframe, and source.
    ///
    /// Empty labels fall back to the Step 3 defaults. The symbol is
    /// upper-cased; a source claiming to be live is refused and
    /// normalised to testnet, since this build is testnet-only.
    pub fn new(symbol: &str, timeframe: &str, source: &str) -> Self {
        Self {
            phase: FetchPhase::Idle,
            symbol: normalise_symbol(symbol),
            timeframe: normalise_label(timeframe, DEFAULT_TIMEFRAME),
            source: normalise_source(source),
            counts: FetchCounts::default(),
            attempts: 0,
            successes: 0,
            failures: 0,
            last_error_kind: None,
            last_error_message: String::new(),
            started_at_ms: None,
            finished_at_ms: None,
            last_success_at_ms: None,
            history: Vec::new(),
        }
    }

    /// Idle model for the Step 3 defaults (BTCUSDT, 15m, testnet).
    pub fn idle() -> Self {
        Self::default()
    }

    /// True while a fetch is in progress.
    pub fn is_busy(&self) -> bool {
        self.phase.is_busy()
    }

    /// True when a new fetch may be started.
    pub fn can_start_fetch(&self) -> bool {
        self.phase.can_start()
    }

    /// True when the last fetch failed in a way worth retrying.
    pub fn can_retry(&self) -> bool {
        self.phase == FetchPhase::Error
            && self
                .last_error_kind
                .is_some_and(|kind| kind.is_retryable())
    }

    /// Number of recorded history events.
    pub fn history_len(&self) -> usize {
        self.history.len()
    }

    /// True when no transition has been recorded yet.
    pub fn history_is_empty(&self) -> bool {
        self.history.is_empty()
    }

    /// Most recent history event, if any.
    pub fn last_event(&self) -> Option<&FetchEvent> {
        self.history.last()
    }

    /// Starts a fetch of `requested` items at `now_ms`.
    ///
    /// Returns `false` without changing anything if a fetch is already
    /// in progress. The previous error is cleared; cumulative totals
    /// and history are kept.
    pub fn begin_fetch(&mut self, requested: usize, now_ms: Option<u64>) -> bool {
        if self.is_busy() {
            return false;
        }
        self.phase = FetchPhase::Fetching;
        self.counts = FetchCounts::requested_only(requested);
        self.attempts = self.attempts.saturating_add(1);
        self.last_error_kind = None;
        self.last_error_message.clear();
        self.started_at_ms = now_ms;
        self.finished_at_ms = None;
        self.push_event(now_ms, "");
        true
    }

    /// Records progress while fetching.
    ///
    /// `received` and `failed` are monotonic: lower values than already
    /// recorded are ignored, so out-of-order progress callbacks cannot
    /// move the display backwards. Returns `false` when not fetching.
    pub fn mark_progress(&mut self, received: usize, failed: usize) -> bool {
        if !self.is_busy() {
            return false;
        }
        self.counts.received = self.counts.received.max(received);
        self.counts.failed = self.counts.failed.max(failed);
        true
    }

    /// Finishes the in-progress fetch successfully.
    ///
    /// `received` is the final received count (never below the progress
    /// already recorded). Returns `false` when no fetch is in progress.
    pub fn finish_ok(&mut self, received: usize, now_ms: Option<u64>) -> bool {
        if !self.is_busy() {
            return false;
        }
        self.phase = FetchPhase::Ok;
        self.counts.received = self.counts.received.max(received);
        self.successes = self.successes.saturating_add(1);
        self.finished_at_ms = now_ms;
        if now_ms.is_some() {
            self.last_success_at_ms = now_ms;
        }
        self.push_event(now_ms, "");
        true
    }

    /// Finishes the in-progress fetch with an error.
    ///
    /// The message is sanitised (trimmed, control characters removed,
    /// length capped). Returns `false` when no fetch is in progress.
    pub fn finish_error(
        &mut self,
        kind: FetchErrorKind,
        message: &str,
        now_ms: Option<u64>,
    ) -> bool {
        if !self.is_busy() {
            return false;
        }
        self.phase = FetchPhase::Error;
        self.failures = self.failures.saturating_add(1);
        self.last_error_kind = Some(kind);
        self.last_error_message = sanitise_message(message);
        self.finished_at_ms = now_ms;
        let stored = self.last_error_message.clone();
        self.push_event(now_ms, &stored);
        true
    }

    /// Returns to idle, keeping symbol, timeframe, source, cumulative
    /// totals, last-success time, and history.
    pub fn reset(&mut self) {
        self.phase = FetchPhase::Idle;
        self.counts = FetchCounts::default();
        self.last_error_kind = None;
        self.last_error_message.clear();
        self.started_at_ms = None;
        self.finished_at_ms = None;
    }

    /// Returns to a pristine idle model, clearing totals and history
    /// as well. Symbol, timeframe, and source are kept.
    pub fn reset_all(&mut self) {
        self.reset();
        self.attempts = 0;
        self.successes = 0;
        self.failures = 0;
        self.last_success_at_ms = None;
        self.history.clear();
    }

    /// Changes the symbol and timeframe context, returning to idle.
    ///
    /// Refused (returns `false`) while a fetch is in progress, so the
    /// label can never claim one symbol while fetching another.
    pub fn retarget(&mut self, symbol: &str, timeframe: &str) -> bool {
        if self.is_busy() {
            return false;
        }
        self.symbol = normalise_symbol(symbol);
        self.timeframe = normalise_label(timeframe, DEFAULT_TIMEFRAME);
        self.reset();
        true
    }

    /// Duration of the last finished fetch, when both stamps are known.
    pub fn last_duration_ms(&self) -> Option<u64> {
        match (self.started_at_ms, self.finished_at_ms) {
            (Some(start), Some(finish)) => Some(finish.saturating_sub(start)),
            _ => None,
        }
    }

    /// How long the current fetch has been running at `now_ms`.
    pub fn elapsed_ms(&self, now_ms: u64) -> Option<u64> {
        if !self.is_busy() {
            return None;
        }
        self.started_at_ms.map(|start| now_ms.saturating_sub(start))
    }

    /// True when there is no successful fetch within `max_age_ms`.
    ///
    /// A model that has never succeeded is stale by definition.
    pub fn is_stale(&self, now_ms: u64, max_age_ms: u64) -> bool {
        match self.last_success_at_ms {
            Some(success) => now_ms.saturating_sub(success) > max_age_ms,
            None => true,
        }
    }

    /// Success share of finished attempts, in `0.0..=1.0`.
    ///
    /// Zero when nothing has finished yet. This is a reliability count
    /// of fetches, not a trading accuracy figure.
    pub fn fetch_success_ratio(&self) -> f64 {
        let finished = self.successes.saturating_add(self.failures);
        if finished == 0 {
            return 0.0;
        }
        let ratio = self.successes as f64 / finished as f64;
        ratio.clamp(0.0, 1.0)
    }

    /// Context label such as `"BTCUSDT 15m (testnet)"`.
    pub fn context_label(&self) -> String {
        format!("{} {} ({})", self.symbol, self.timeframe, self.source)
    }

    /// Short status label for a toolbar or status bar, for example
    /// `"Fetching BTCUSDT 15m: 42/100 candles (42%)"`,
    /// `"OK BTCUSDT 15m: 100/100 candles"`, or
    /// `"Error BTCUSDT 15m: Timed out"`.
    pub fn label(&self) -> String {
        match self.phase {
            FetchPhase::Idle => format!("Idle {}", self.context_label()),
            FetchPhase::Fetching => format!(
                "Fetching {} {}: {} ({}%)",
                self.symbol,
                self.timeframe,
                self.counts.label(),
                self.counts.completion_percent(),
            ),
            FetchPhase::Ok => format!(
                "OK {} {}: {}",
                self.symbol,
                self.timeframe,
                self.counts.label(),
            ),
            FetchPhase::Error => {
                let kind = self
                    .last_error_kind
                    .map_or("Unknown error", |kind| kind.label());
                if self.last_error_message.is_empty() {
                    format!("Error {} {}: {kind}", self.symbol, self.timeframe)
                } else {
                    format!(
                        "Error {} {}: {kind} - {}",
                        self.symbol,
                        self.timeframe,
                        self.last_error_message,
                    )
                }
            }
        }
    }

    /// Longer detail label including attempt totals, for a panel or
    /// tooltip, for example
    /// `"OK BTCUSDT 15m: 100/100 candles, attempts 3 (ok 2, failed 1)"`.
    pub fn detail_label(&self) -> String {
        format!(
            "{}, attempts {} (ok {}, failed {})",
            self.label(),
            self.attempts,
            self.successes,
            self.failures,
        )
    }

    /// Appends a transition event, dropping the oldest beyond the cap.
    pub fn push_event(&mut self, at_ms: Option<u64>, message: &str) {
        let event = FetchEvent::new(self.phase, at_ms, self.counts, message);
        self.history.push(event);
        while self.history.len() > MAX_HISTORY {
            self.history.remove(0);
        }
    }
}

impl fmt::Display for FetchStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.label())
    }
}

/// Normalises a symbol: trimmed, upper-cased, length-capped, with the
/// default symbol substituted for empty input.
pub fn normalise_symbol(symbol: &str) -> String {
    let trimmed = symbol.trim();
    if trimmed.is_empty() {
        return DEFAULT_SYMBOL.to_string();
    }
    trimmed
        .chars()
        .filter(|ch| !ch.is_control())
        .take(MAX_LABEL_CHARS)
        .collect::<String>()
        .to_uppercase()
}

/// Normalises a free label: trimmed, control characters removed,
/// length-capped, with `fallback` substituted for empty input.
pub fn normalise_label(label: &str, fallback: &str) -> String {
    let cleaned: String = label
        .trim()
        .chars()
        .filter(|ch| !ch.is_control())
        .take(MAX_LABEL_CHARS)
        .collect();
    if cleaned.trim().is_empty() {
        fallback.to_string()
    } else {
        cleaned.trim().to_string()
    }
}

/// Normalises a source label, refusing any claim of a live source.
///
/// This build is testnet-only, so a label mentioning "live" without
/// also mentioning "testnet" is replaced by the testnet default rather
/// than displayed as if live data were in use.
pub fn normalise_source(source: &str) -> String {
    let cleaned = normalise_label(source, DEFAULT_SOURCE);
    let lowered = cleaned.to_lowercase();
    if lowered.contains("live") && !lowered.contains("testnet") {
        return DEFAULT_SOURCE.to_string();
    }
    cleaned
}

/// Sanitises a caller message for display: control characters become
/// spaces, runs of whitespace collapse, and length is capped with an
/// ellipsis marker when truncated.
pub fn sanitise_message(message: &str) -> String {
    let mut cleaned = String::new();
    let mut last_was_space = true;
    for ch in message.chars() {
        if ch.is_control() || ch.is_whitespace() {
            if !last_was_space {
                cleaned.push(' ');
                last_was_space = true;
            }
        } else {
            cleaned.push(ch);
            last_was_space = false;
        }
    }
    let trimmed = cleaned.trim();
    if trimmed.chars().count() <= MAX_MESSAGE_CHARS {
        return trimmed.to_string();
    }
    let mut capped: String = trimmed.chars().take(MAX_MESSAGE_CHARS).collect();
    capped.push_str("...");
    capped
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(actual: f64, expected: f64) -> bool {
        (actual - expected).abs() < 1e-9
    }

    #[test]
    fn idle_defaults_match_owner_gate() {
        let status = FetchStatus::idle();
        assert_eq!(status.phase, FetchPhase::Idle);
        assert_eq!(status.symbol, "BTCUSDT");
        assert_eq!(status.timeframe, "15m");
        assert_eq!(status.source, "testnet");
        assert!(status.can_start_fetch());
        assert!(!status.is_busy());
        assert!(status.history_is_empty());
        assert_eq!(status.label(), "Idle BTCUSDT 15m (testnet)");
        assert!(close(status.fetch_success_ratio(), 0.0));
    }

    #[test]
    fn happy_path_counts_and_labels() {
        let mut status = FetchStatus::default();
        assert!(status.begin_fetch(100, Some(1_000)));
        assert!(status.is_busy());
        assert_eq!(status.attempts, 1);
        assert!(status.mark_progress(42, 0));
        assert_eq!(status.label(), "Fetching BTCUSDT 15m: 42/100 candles (42%)");
        assert_eq!(status.counts.remaining(), 58);
        assert!(close(status.counts.completion_ratio(), 0.42));
        assert!(status.finish_ok(100, Some(1_750)));
        assert_eq!(status.phase, FetchPhase::Ok);
        assert_eq!(status.successes, 1);
        assert_eq!(status.last_duration_ms(), Some(750));
        assert_eq!(status.last_success_at_ms, Some(1_750));
        assert_eq!(status.label(), "OK BTCUSDT 15m: 100/100 candles");
        assert_eq!(
            status.detail_label(),
            "OK BTCUSDT 15m: 100/100 candles, attempts 1 (ok 1, failed 0)",
        );
        assert_eq!(status.history_len(), 2);
    }

    #[test]
    fn duplicate_begin_and_stray_finish_are_refused() {
        let mut status = FetchStatus::default();
        assert!(!status.finish_ok(10, Some(0)));
        assert!(!status.finish_error(FetchErrorKind::Network, "x", Some(0)));
        assert!(!status.mark_progress(5, 0));
        assert_eq!(status.attempts, 0);
        assert!(status.begin_fetch(10, Some(0)));
        assert!(!status.begin_fetch(10, Some(1)));
        assert_eq!(status.attempts, 1);
        assert!(status.finish_ok(10, Some(2)));
        assert!(!status.finish_ok(10, Some(3)));
        assert_eq!(status.successes, 1);
    }

    #[test]
    fn progress_is_monotonic_and_counts_saturate() {
        let mut status = FetchStatus::default();
        assert!(status.begin_fetch(10, None));
        assert!(status.mark_progress(8, 1));
        assert!(status.mark_progress(3, 0));
        assert_eq!(status.counts.received, 8);
        assert_eq!(status.counts.failed, 1);
        assert_eq!(status.counts.remaining(), 1);
        assert!(!status.counts.is_complete());
        let huge = FetchCounts::new(usize::MAX, usize::MAX, usize::MAX);
        assert_eq!(huge.accounted(), usize::MAX);
        assert_eq!(huge.remaining(), 0);
        assert!(huge.is_complete());
        assert!(close(huge.completion_ratio(), 1.0));
        assert_eq!(huge.completion_percent(), 100);
    }

    #[test]
    fn error_path_label_retry_and_recovery() {
        let mut status = FetchStatus::default();
        assert!(status.begin_fetch(50, Some(100)));
        assert!(status.finish_error(
            FetchErrorKind::Timeout,
            "  no   answer\nfrom host ",
            Some(200),
        ));
        assert_eq!(status.phase, FetchPhase::Error);
        assert_eq!(status.failures, 1);
        assert_eq!(status.last_error_message, "no answer from host");
        assert_eq!(status.label(), "Error BTCUSDT 15m: Timed out - no answer from host");
        assert!(status.can_retry());
        assert!(status.begin_fetch(50, Some(300)));
        assert_eq!(status.last_error_kind, None);
        assert!(status.finish_error(FetchErrorKind::Refused, "", Some(400)));
        assert!(!status.can_retry());
        assert_eq!(status.label(), "Error BTCUSDT 15m: Refused");
        assert!(close(status.fetch_success_ratio(), 0.0));
    }

    #[test]
    fn live_source_is_refused_and_labels_normalised() {
        let status = FetchStatus::new(" btcusdt ", "", "live");
        assert_eq!(status.symbol, "BTCUSDT");
        assert_eq!(status.timeframe, "15m");
        assert_eq!(status.source, "testnet");
        let blank = FetchStatus::new("", "  ", "");
        assert_eq!(blank.symbol, "BTCUSDT");
        assert_eq!(blank.source, "testnet");
        assert_eq!(normalise_source("testnet (not live)"), "testnet (not live)");
        assert_eq!(normalise_source("LIVE feed"), "testnet");
    }

    #[test]
    fn staleness_and_elapsed_use_caller_timestamps() {
        let mut status = FetchStatus::default();
        assert!(status.is_stale(10_000, 5_000));
        assert_eq!(status.elapsed_ms(10_000), None);
        assert!(status.begin_fetch(10, Some(1_000)));
        assert_eq!(status.elapsed_ms(1_400), Some(400));
        assert_eq!(status.elapsed_ms(500), Some(0));
        assert!(status.finish_ok(10, Some(2_000)));
        assert!(!status.is_stale(6_000, 5_000));
        assert!(status.is_stale(8_000, 5_000));
        assert_eq!(status.elapsed_ms(9_000), None);
    }

    #[test]
    fn reset_keeps_totals_reset_all_clears_them() {
        let mut status = FetchStatus::default();
        assert!(status.begin_fetch(10, Some(0)));
        assert!(status.finish_ok(10, Some(1)));
        status.reset();
        assert_eq!(status.phase, FetchPhase::Idle);
        assert_eq!(status.attempts, 1);
        assert_eq!(status.successes, 1);
        assert_eq!(status.last_success_at_ms, Some(1));
        assert_eq!(status.history_len(), 2);
        status.reset_all();
        assert_eq!(status.attempts, 0);
        assert_eq!(status.last_success_at_ms, None);
        assert!(status.history_is_empty());
    }

    #[test]
    fn retarget_refused_while_fetching() {
        let mut status = FetchStatus::default();
        assert!(status.begin_fetch(10, None));
        assert!(!status.retarget("ethusdt", "1h"));
        assert_eq!(status.symbol, "BTCUSDT");
        assert!(status.finish_ok(10, None));
        assert!(status.retarget("ethusdt", "1h"));
        assert_eq!(status.symbol, "ETHUSDT");
        assert_eq!(status.timeframe, "1h");
        assert_eq!(status.phase, FetchPhase::Idle);
    }

    #[test]
    fn history_is_bounded_and_events_labelled() {
        let mut status = FetchStatus::default();
        for _ in 0..(MAX_HISTORY + 5) {
            assert!(status.begin_fetch(1, None));
            assert!(status.finish_ok(1, None));
        }
        assert_eq!(status.history_len(), MAX_HISTORY);
        let last = status.last_event().expect("history non-empty");
        assert_eq!(last.phase, FetchPhase::Ok);
        assert_eq!(last.label(), "ok: 1/1 candles");
        let event = FetchEvent::new(FetchPhase::Error, None, FetchCounts::new(10, 3, 1), "boom");
        assert_eq!(event.label(), "error: 3/10 candles - boom");
    }

    #[test]
    fn counts_edge_cases_and_message_cap() {
        let empty = FetchCounts::default();
        assert!(empty.is_empty());
        assert!(!empty.is_complete());
        assert!(close(empty.completion_ratio(), 0.0));
        assert_eq!(empty.label(), "0 candles");
        let over = FetchCounts::new(10, 12, 0);
        assert_eq!(over.excess(), 2);
        assert_eq!(over.remaining(), 0);
        assert!(close(over.completion_ratio(), 1.0));
        let long = "x".repeat(MAX_MESSAGE_CHARS + 50);
        let capped = sanitise_message(&long);
        assert_eq!(capped.chars().count(), MAX_MESSAGE_CHARS + 3);
        assert!(capped.ends_with("..."));
        assert_eq!(sanitise_message(" \n\t "), "");
    }

    #[test]
    fn phase_and_error_kind_helpers() {
        assert_eq!(FetchPhase::Idle.as_str(), "idle");
        assert_eq!(FetchPhase::Fetching.label(), "Fetching");
        assert!(FetchPhase::Ok.is_terminal());
        assert!(FetchPhase::Error.can_start());
        assert!(!FetchPhase::Fetching.can_start());
        assert_eq!(format!("{}", FetchPhase::Ok), "OK");
        assert!(FetchErrorKind::Network.is_retryable());
        assert!(!FetchErrorKind::Parse.is_retryable());
        assert_eq!(FetchErrorKind::Http.as_str(), "http");
        assert_eq!(format!("{}", FetchErrorKind::Timeout), "Timed out");
    }
}
