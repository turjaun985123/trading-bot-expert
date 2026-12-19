//! Audit record builders and formatters for fetch and replay events.
//!
//! This module is pure logic: it performs no network or file I/O, holds no
//! credentials, and knows nothing about any live endpoint. Callers describe a
//! completed candle fetch (for example from a labelled testnet fixture) or a
//! completed deterministic replay, and this module turns that description
//! into a structured [`AuditRecord`] that can be rendered as a human line, a
//! `key=value` log line, a CSV row, or a JSON object.
//!
//! Records carry a monotonically assigned sequence number and a small
//! FNV-1a checksum over their canonical form. When records are produced
//! through [`AuditRecordBuilder`], each record also embeds the previous
//! record's checksum, forming a tamper-evident chain that can be checked
//! with [`AuditRecord::verify_checksum`]. Sensitive-looking field values
//! (keys, tokens, secrets, passwords) are redacted before they can reach
//! any formatter.

use std::fmt;

/// Header line matching [`AuditRecord::to_csv_row`].
pub const AUDIT_CSV_HEADER: &str =
    "seq,kind,recorded_at_ms,symbol,timeframe,outcome,duration_ms,summary,checksum";

/// Timeframes accepted by [`normalize_timeframe`].
pub const SUPPORTED_TIMEFRAMES: [&str; 15] = [
    "1m", "3m", "5m", "15m", "30m", "1h", "2h", "4h", "6h", "8h", "12h", "1d", "3d", "1w", "1M",
];

/// Maximum length, in characters, of a sanitized audit field value.
pub const MAX_FIELD_VALUE_CHARS: usize = 200;

/// Replacement text used for sensitive field values.
pub const REDACTED_VALUE: &str = "[REDACTED]";

/// The kind of event an audit record describes.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum AuditKind {
    /// A candle fetch attempt.
    #[default]
    Fetch,
    /// A deterministic replay over stored candles.
    Replay,
}

impl AuditKind {
    /// Stable lowercase label for this kind.
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Fetch => "fetch",
            Self::Replay => "replay",
        }
    }

    /// Parse a label produced by [`AuditKind::as_str`].
    pub fn from_label(text: &str) -> Option<Self> {
        match text.trim().to_ascii_lowercase().as_str() {
            "fetch" => Some(Self::Fetch),
            "replay" => Some(Self::Replay),
            _ => None,
        }
    }

    /// Every kind, in declaration order.
    pub fn all() -> [Self; 2] {
        [Self::Fetch, Self::Replay]
    }
}

impl fmt::Display for AuditKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Outcome of a candle fetch attempt.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum FetchOutcome {
    /// All requested candles were received.
    Success,
    /// Some, but not all, requested candles were received.
    Partial,
    /// The fetch completed and returned no candles.
    #[default]
    Empty,
    /// The fetch failed, for example with a transport or parse error.
    Failed,
    /// The fetch was refused before any request was made.
    Refused,
}

impl FetchOutcome {
    /// Stable snake-case label for this outcome.
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Success => "success",
            Self::Partial => "partial",
            Self::Empty => "empty",
            Self::Failed => "failed",
            Self::Refused => "refused",
        }
    }

    /// Parse a label produced by [`FetchOutcome::as_str`].
    pub fn from_label(text: &str) -> Option<Self> {
        match text.trim().to_ascii_lowercase().as_str() {
            "success" => Some(Self::Success),
            "partial" => Some(Self::Partial),
            "empty" => Some(Self::Empty),
            "failed" => Some(Self::Failed),
            "refused" => Some(Self::Refused),
            _ => None,
        }
    }

    /// Every outcome, in declaration order.
    pub fn all() -> [Self; 5] {
        [
            Self::Success,
            Self::Partial,
            Self::Empty,
            Self::Failed,
            Self::Refused,
        ]
    }

    /// True when at least some usable candles arrived.
    pub fn is_success(&self) -> bool {
        matches!(self, Self::Success | Self::Partial)
    }

    /// True when the fetch produced nothing usable due to an error or refusal.
    pub fn is_failure(&self) -> bool {
        matches!(self, Self::Failed | Self::Refused)
    }
}

impl fmt::Display for FetchOutcome {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Outcome of a deterministic replay over stored candles.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum ReplayOutcome {
    /// Replay finished and produced at least one signal.
    Completed,
    /// Replay finished cleanly but produced no signals.
    CompletedNoSignals,
    /// Replay had no candles to process.
    #[default]
    EmptyInput,
    /// Replay failed partway through.
    Failed,
    /// Replay was aborted before completion.
    Aborted,
}

impl ReplayOutcome {
    /// Stable snake-case label for this outcome.
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Completed => "completed",
            Self::CompletedNoSignals => "completed_no_signals",
            Self::EmptyInput => "empty_input",
            Self::Failed => "failed",
            Self::Aborted => "aborted",
        }
    }

    /// Parse a label produced by [`ReplayOutcome::as_str`].
    pub fn from_label(text: &str) -> Option<Self> {
        match text.trim().to_ascii_lowercase().as_str() {
            "completed" => Some(Self::Completed),
            "completed_no_signals" => Some(Self::CompletedNoSignals),
            "empty_input" => Some(Self::EmptyInput),
            "failed" => Some(Self::Failed),
            "aborted" => Some(Self::Aborted),
            _ => None,
        }
    }

    /// Every outcome, in declaration order.
    pub fn all() -> [Self; 5] {
        [
            Self::Completed,
            Self::CompletedNoSignals,
            Self::EmptyInput,
            Self::Failed,
            Self::Aborted,
        ]
    }

    /// True when the replay ran to completion.
    pub fn is_success(&self) -> bool {
        matches!(self, Self::Completed | Self::CompletedNoSignals)
    }

    /// True when the replay did not run to completion.
    pub fn is_failure(&self) -> bool {
        matches!(self, Self::Failed | Self::Aborted)
    }
}

impl fmt::Display for ReplayOutcome {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Why an audit record could not be built from its input.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum AuditBuildError {
    /// The symbol was empty after trimming.
    EmptySymbol,
    /// The symbol contained characters other than ASCII alphanumerics,
    /// or its length was outside the accepted range.
    InvalidSymbol(String),
    /// The timeframe was empty after trimming.
    EmptyTimeframe,
    /// The timeframe is not one of [`SUPPORTED_TIMEFRAMES`].
    InvalidTimeframe(String),
    /// Strategy periods were unusable: fast must be at least 1 and slow
    /// must be greater than fast.
    InvalidPeriods {
        /// The fast period supplied by the caller.
        fast: u32,
        /// The slow period supplied by the caller.
        slow: u32,
    },
    /// The last candle open time precedes the first candle open time.
    TimeRangeInverted {
        /// First candle open time in milliseconds.
        first_open_time_ms: i64,
        /// Last candle open time in milliseconds.
        last_open_time_ms: i64,
    },
}

impl AuditBuildError {
    /// Human-readable description of the problem.
    pub fn message(&self) -> String {
        match self {
            Self::EmptySymbol => "symbol is empty".to_string(),
            Self::InvalidSymbol(symbol) => format!("invalid symbol: {symbol}"),
            Self::EmptyTimeframe => "timeframe is empty".to_string(),
            Self::InvalidTimeframe(timeframe) => format!("unsupported timeframe: {timeframe}"),
            Self::InvalidPeriods { fast, slow } => {
                format!("invalid periods: fast={fast} slow={slow}")
            }
            Self::TimeRangeInverted {
                first_open_time_ms,
                last_open_time_ms,
            } => {
                format!("time range inverted: first={first_open_time_ms} last={last_open_time_ms}")
            }
        }
    }
}

impl fmt::Display for AuditBuildError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message())
    }
}

impl std::error::Error for AuditBuildError {}

/// Caller-supplied description of one fetch event.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct FetchAuditInput {
    /// Trading pair symbol, for example `BTCUSDT`.
    pub symbol: String,
    /// Candle timeframe label, for example `15m`.
    pub timeframe: String,
    /// Where the candles came from, for example `testnet-fixture`.
    pub source: String,
    /// Number of candles the caller asked for.
    pub requested_limit: u32,
    /// Number of candles actually received.
    pub received_count: u32,
    /// Open time of the first received candle, in milliseconds.
    pub first_open_time_ms: Option<i64>,
    /// Open time of the last received candle, in milliseconds.
    pub last_open_time_ms: Option<i64>,
    /// When the fetch started, in milliseconds since the epoch.
    pub started_at_ms: i64,
    /// When the fetch finished, in milliseconds since the epoch.
    pub finished_at_ms: i64,
    /// How the fetch ended.
    pub outcome: FetchOutcome,
    /// HTTP status code, when the fetch involved an HTTP response.
    pub http_status: Option<u16>,
    /// Error detail for failed or refused fetches.
    pub error_message: Option<String>,
}

impl FetchAuditInput {
    /// New input for `symbol`/`timeframe`, sourced from a testnet fixture
    /// by default so synthetic data is never mistaken for live data.
    pub fn new(symbol: &str, timeframe: &str) -> Self {
        Self {
            symbol: symbol.to_string(),
            timeframe: timeframe.to_string(),
            source: "testnet-fixture".to_string(),
            ..Self::default()
        }
    }

    /// Set the source label.
    pub fn with_source(mut self, source: &str) -> Self {
        self.source = source.to_string();
        self
    }

    /// Set requested and received candle counts.
    pub fn with_counts(mut self, requested_limit: u32, received_count: u32) -> Self {
        self.requested_limit = requested_limit;
        self.received_count = received_count;
        self
    }

    /// Set start and finish timestamps in milliseconds.
    pub fn with_times(mut self, started_at_ms: i64, finished_at_ms: i64) -> Self {
        self.started_at_ms = started_at_ms;
        self.finished_at_ms = finished_at_ms;
        self
    }

    /// Set first and last received candle open times in milliseconds.
    pub fn with_open_range(
        mut self,
        first_open_time_ms: Option<i64>,
        last_open_time_ms: Option<i64>,
    ) -> Self {
        self.first_open_time_ms = first_open_time_ms;
        self.last_open_time_ms = last_open_time_ms;
        self
    }

    /// Set the fetch outcome.
    pub fn with_outcome(mut self, outcome: FetchOutcome) -> Self {
        self.outcome = outcome;
        self
    }

    /// Set the HTTP status code, if any.
    pub fn with_http_status(mut self, http_status: Option<u16>) -> Self {
        self.http_status = http_status;
        self
    }

    /// Set the error detail, if any.
    pub fn with_error(mut self, error_message: Option<&str>) -> Self {
        self.error_message = error_message.map(str::to_string);
        self
    }
}

/// Caller-supplied description of one replay event.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReplayAuditInput {
    /// Trading pair symbol, for example `BTCUSDT`.
    pub symbol: String,
    /// Candle timeframe label, for example `15m`.
    pub timeframe: String,
    /// Strategy label, for example `ma-crossover`.
    pub strategy: String,
    /// Fast moving-average period.
    pub fast_period: u32,
    /// Slow moving-average period.
    pub slow_period: u32,
    /// Number of candles replayed.
    pub candle_count: u64,
    /// Number of signals the replay produced.
    pub signal_count: u64,
    /// Open time of the first replayed candle, in milliseconds.
    pub first_open_time_ms: Option<i64>,
    /// Open time of the last replayed candle, in milliseconds.
    pub last_open_time_ms: Option<i64>,
    /// When the replay started, in milliseconds since the epoch.
    pub started_at_ms: i64,
    /// When the replay finished, in milliseconds since the epoch.
    pub finished_at_ms: i64,
    /// How the replay ended.
    pub outcome: ReplayOutcome,
    /// Error detail for failed or aborted replays.
    pub error_message: Option<String>,
}

impl Default for ReplayAuditInput {
    fn default() -> Self {
        Self {
            symbol: String::new(),
            timeframe: String::new(),
            strategy: "ma-crossover".to_string(),
            fast_period: 9,
            slow_period: 21,
            candle_count: 0,
            signal_count: 0,
            first_open_time_ms: None,
            last_open_time_ms: None,
            started_at_ms: 0,
            finished_at_ms: 0,
            outcome: ReplayOutcome::default(),
            error_message: None,
        }
    }
}

impl ReplayAuditInput {
    /// New input for `symbol`/`timeframe` with the default MA crossover
    /// periods (fast 9, slow 21).
    pub fn new(symbol: &str, timeframe: &str) -> Self {
        Self {
            symbol: symbol.to_string(),
            timeframe: timeframe.to_string(),
            ..Self::default()
        }
    }

    /// Set the strategy label.
    pub fn with_strategy(mut self, strategy: &str) -> Self {
        self.strategy = strategy.to_string();
        self
    }

    /// Set fast and slow moving-average periods.
    pub fn with_periods(mut self, fast_period: u32, slow_period: u32) -> Self {
        self.fast_period = fast_period;
        self.slow_period = slow_period;
        self
    }

    /// Set replayed candle and produced signal counts.
    pub fn with_counts(mut self, candle_count: u64, signal_count: u64) -> Self {
        self.candle_count = candle_count;
        self.signal_count = signal_count;
        self
    }

    /// Set start and finish timestamps in milliseconds.
    pub fn with_times(mut self, started_at_ms: i64, finished_at_ms: i64) -> Self {
        self.started_at_ms = started_at_ms;
        self.finished_at_ms = finished_at_ms;
        self
    }

    /// Set first and last replayed candle open times in milliseconds.
    pub fn with_open_range(
        mut self,
        first_open_time_ms: Option<i64>,
        last_open_time_ms: Option<i64>,
    ) -> Self {
        self.first_open_time_ms = first_open_time_ms;
        self.last_open_time_ms = last_open_time_ms;
        self
    }

    /// Set the replay outcome.
    pub fn with_outcome(mut self, outcome: ReplayOutcome) -> Self {
        self.outcome = outcome;
        self
    }

    /// Set the error detail, if any.
    pub fn with_error(mut self, error_message: Option<&str>) -> Self {
        self.error_message = error_message.map(str::to_string);
        self
    }
}

/// One sanitized key/value pair attached to an audit record.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct AuditField {
    /// Sanitized key: lowercase ASCII alphanumerics and underscores.
    pub key: String,
    /// Sanitized value, redacted when the key looks sensitive.
    pub value: String,
}

impl AuditField {
    /// New field with key and value sanitized for audit output.
    pub fn new(key: &str, value: &str) -> Self {
        let clean_key = sanitize_audit_key(key);
        let clean_value = sanitize_audit_value(&clean_key, value);
        Self {
            key: clean_key,
            value: clean_value,
        }
    }
}

/// A built audit record for one fetch or replay event.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct AuditRecord {
    /// Sequence number assigned by the builder, starting at 1.
    pub seq: u64,
    /// Whether this record describes a fetch or a replay.
    pub kind: AuditKind,
    /// When the event finished, in milliseconds since the epoch.
    pub recorded_at_ms: i64,
    /// Normalized symbol, for example `BTCUSDT`.
    pub symbol: String,
    /// Normalized timeframe label, for example `15m`.
    pub timeframe: String,
    /// Outcome label, from the fetch or replay outcome enums.
    pub outcome: String,
    /// Event duration in milliseconds, clamped at zero on clock skew.
    pub duration_ms: i64,
    /// One-line human summary of the event.
    pub summary: String,
    /// Ordered detail fields; keys are unique within a record.
    pub fields: Vec<AuditField>,
    /// Hex checksum over [`AuditRecord::canonical_form`].
    pub checksum: String,
}

impl AuditRecord {
    /// Number of detail fields on this record.
    pub fn len(&self) -> usize {
        self.fields.len()
    }

    /// True when this record has no detail fields.
    pub fn is_empty(&self) -> bool {
        self.fields.is_empty()
    }

    /// Look up a detail field value by key.
    pub fn field(&self, key: &str) -> Option<&str> {
        let clean_key = sanitize_audit_key(key);
        self.fields
            .iter()
            .find(|field| field.key == clean_key)
            .map(|field| field.value.as_str())
    }

    /// True when a detail field with `key` is present.
    pub fn has_field(&self, key: &str) -> bool {
        self.field(key).is_some()
    }

    /// Insert or replace a detail field. This invalidates the checksum
    /// until [`AuditRecord::refresh_checksum`] is called.
    pub fn set_field(&mut self, key: &str, value: &str) {
        let new_field = AuditField::new(key, value);
        if let Some(existing) = self
            .fields
            .iter_mut()
            .find(|field| field.key == new_field.key)
        {
            existing.value = new_field.value;
        } else {
            self.fields.push(new_field);
        }
    }

    /// Canonical string the checksum is computed over. The checksum
    /// itself is excluded; every other field is included in order.
    pub fn canonical_form(&self) -> String {
        let mut out = String::new();
        out.push_str(&self.seq.to_string());
        out.push('|');
        out.push_str(self.kind.as_str());
        out.push('|');
        out.push_str(&self.recorded_at_ms.to_string());
        out.push('|');
        out.push_str(&self.symbol);
        out.push('|');
        out.push_str(&self.timeframe);
        out.push('|');
        out.push_str(&self.outcome);
        out.push('|');
        out.push_str(&self.duration_ms.to_string());
        out.push('|');
        out.push_str(&self.summary);
        for field in &self.fields {
            out.push('|');
            out.push_str(&field.key);
            out.push('=');
            out.push_str(&field.value);
        }
        out
    }

    /// Recompute and store the checksum from the current contents.
    pub fn refresh_checksum(&mut self) {
        self.checksum = audit_checksum(&self.canonical_form());
    }

    /// True when the stored checksum matches the current contents.
    pub fn verify_checksum(&self) -> bool {
        !self.checksum.is_empty() && self.checksum == audit_checksum(&self.canonical_form())
    }

    /// One-line human rendering, for example for a terminal status view.
    pub fn human_line(&self) -> String {
        let seq = self.seq;
        let kind = self.kind.as_str();
        let summary = &self.summary;
        let duration_ms = self.duration_ms;
        format!("#{seq} [{kind}] {summary} ({duration_ms} ms)")
    }

    /// `key=value` log line; values containing spaces or separators are
    /// double-quoted with backslash escapes.
    pub fn to_log_line(&self) -> String {
        let mut tokens: Vec<String> = Vec::new();
        tokens.push(format!("seq={}", self.seq));
        tokens.push(format!("kind={}", self.kind.as_str()));
        tokens.push(format!("recorded_at_ms={}", self.recorded_at_ms));
        tokens.push(format!("symbol={}", escape_log_value(&self.symbol)));
        tokens.push(format!("timeframe={}", escape_log_value(&self.timeframe)));
        tokens.push(format!("outcome={}", escape_log_value(&self.outcome)));
        tokens.push(format!("duration_ms={}", self.duration_ms));
        tokens.push(format!("summary={}", escape_log_value(&self.summary)));
        for field in &self.fields {
            let key = &field.key;
            let value = escape_log_value(&field.value);
            tokens.push(format!("{key}={value}"));
        }
        tokens.push(format!("checksum={}", escape_log_value(&self.checksum)));
        tokens.join(" ")
    }

    /// CSV row matching [`AUDIT_CSV_HEADER`].
    pub fn to_csv_row(&self) -> String {
        let cells = [
            self.seq.to_string(),
            self.kind.as_str().to_string(),
            self.recorded_at_ms.to_string(),
            self.symbol.clone(),
            self.timeframe.clone(),
            self.outcome.clone(),
            self.duration_ms.to_string(),
            self.summary.clone(),
            self.checksum.clone(),
        ];
        cells
            .iter()
            .map(|cell| escape_csv_field(cell))
            .collect::<Vec<String>>()
            .join(",")
    }

    /// JSON object rendering, with detail fields nested under `fields`.
    pub fn to_json(&self) -> String {
        let mut out = String::new();
        out.push_str("{\"seq\":");
        out.push_str(&self.seq.to_string());
        out.push_str(",\"kind\":");
        out.push_str(&json_string(self.kind.as_str()));
        out.push_str(",\"recorded_at_ms\":");
        out.push_str(&self.recorded_at_ms.to_string());
        out.push_str(",\"symbol\":");
        out.push_str(&json_string(&self.symbol));
        out.push_str(",\"timeframe\":");
        out.push_str(&json_string(&self.timeframe));
        out.push_str(",\"outcome\":");
        out.push_str(&json_string(&self.outcome));
        out.push_str(",\"duration_ms\":");
        out.push_str(&self.duration_ms.to_string());
        out.push_str(",\"summary\":");
        out.push_str(&json_string(&self.summary));
        out.push_str(",\"fields\":{");
        let mut first = true;
        for field in &self.fields {
            if !first {
                out.push(',');
            }
            first = false;
            out.push_str(&json_string(&field.key));
            out.push(':');
            out.push_str(&json_string(&field.value));
        }
        out.push_str("},\"checksum\":");
        out.push_str(&json_string(&self.checksum));
        out.push('}');
        out
    }
}

/// Stateful builder assigning sequence numbers and chaining checksums.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AuditRecordBuilder {
    /// Sequence number the next record will receive.
    pub next_seq: u64,
    /// Checksum of the most recently built record, empty before the first.
    pub last_checksum: String,
}

impl Default for AuditRecordBuilder {
    fn default() -> Self {
        Self::new()
    }
}

impl AuditRecordBuilder {
    /// New builder whose first record gets sequence number 1.
    pub fn new() -> Self {
        Self {
            next_seq: 1,
            last_checksum: String::new(),
        }
    }

    /// New builder starting at `seq` (values below 1 are raised to 1),
    /// for resuming after previously persisted records.
    pub fn starting_at(seq: u64) -> Self {
        Self {
            next_seq: seq.max(1),
            last_checksum: String::new(),
        }
    }

    /// Sequence number the next record will receive.
    pub fn peek_seq(&self) -> u64 {
        self.next_seq
    }

    /// Checksum of the most recently built record, if any.
    pub fn last_checksum(&self) -> &str {
        &self.last_checksum
    }

    /// True before any record has been built (or after [`Self::reset`]).
    pub fn is_fresh(&self) -> bool {
        self.last_checksum.is_empty()
    }

    /// Forget sequence and chain state, back to a fresh builder.
    pub fn reset(&mut self) {
        self.next_seq = 1;
        self.last_checksum.clear();
    }

    /// Build a fetch record, chaining it to the previous record.
    pub fn fetch(&mut self, input: &FetchAuditInput) -> Result<AuditRecord, AuditBuildError> {
        let record = build_fetch_record(self.next_seq, input)?;
        Ok(self.adopt_record(record))
    }

    /// Build a replay record, chaining it to the previous record.
    pub fn replay(&mut self, input: &ReplayAuditInput) -> Result<AuditRecord, AuditBuildError> {
        let record = build_replay_record(self.next_seq, input)?;
        Ok(self.adopt_record(record))
    }

    /// Chain an already-built record to the previous one, advance the
    /// sequence, and return the record with its final checksum.
    pub fn adopt_record(&mut self, mut record: AuditRecord) -> AuditRecord {
        if !self.last_checksum.is_empty() {
            let previous = self.last_checksum.clone();
            record.set_field("prev_checksum", &previous);
            record.refresh_checksum();
        }
        self.next_seq = self.next_seq.saturating_add(1);
        self.last_checksum = record.checksum.clone();
        record
    }
}

/// Aggregate counts over a slice of audit records.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct AuditSummary {
    /// Total records considered.
    pub total: u64,
    /// Records describing fetches.
    pub fetch_count: u64,
    /// Records describing replays.
    pub replay_count: u64,
    /// Records whose outcome counts as success.
    pub success_count: u64,
    /// Records whose outcome counts as failure.
    pub failure_count: u64,
    /// Records whose outcome was empty or empty-input.
    pub empty_count: u64,
    /// Sum of record durations in milliseconds.
    pub total_duration_ms: i64,
    /// Largest single record duration in milliseconds.
    pub max_duration_ms: i64,
}

impl AuditSummary {
    /// Number of records considered, as a `usize`.
    pub fn len(&self) -> usize {
        usize::try_from(self.total).unwrap_or(usize::MAX)
    }

    /// True when no records were considered.
    pub fn is_empty(&self) -> bool {
        self.total == 0
    }

    /// Fraction of records that succeeded, in `0.0..=1.0`.
    pub fn success_rate(&self) -> f64 {
        if self.total == 0 {
            0.0
        } else {
            self.success_count as f64 / self.total as f64
        }
    }

    /// Mean record duration in milliseconds, zero when empty.
    pub fn average_duration_ms(&self) -> f64 {
        if self.total == 0 {
            0.0
        } else {
            self.total_duration_ms as f64 / self.total as f64
        }
    }
}

/// Normalize a symbol: trimmed, uppercased, ASCII alphanumeric, 3-20 chars.
pub fn normalize_symbol(raw: &str) -> Result<String, AuditBuildError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(AuditBuildError::EmptySymbol);
    }
    let length_ok = (3..=20).contains(&trimmed.len());
    let chars_ok = trimmed.chars().all(|ch| ch.is_ascii_alphanumeric());
    if !length_ok || !chars_ok {
        return Err(AuditBuildError::InvalidSymbol(trimmed.to_string()));
    }
    Ok(trimmed.to_ascii_uppercase())
}

/// Normalize a timeframe label against [`SUPPORTED_TIMEFRAMES`].
pub fn normalize_timeframe(raw: &str) -> Result<String, AuditBuildError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(AuditBuildError::EmptyTimeframe);
    }
    if SUPPORTED_TIMEFRAMES.contains(&trimmed) {
        Ok(trimmed.to_string())
    } else {
        Err(AuditBuildError::InvalidTimeframe(trimmed.to_string()))
    }
}

/// Length of one candle for `timeframe` in milliseconds, when known.
/// A month is approximated as 30 days.
pub fn timeframe_to_ms(timeframe: &str) -> Option<i64> {
    let minute: i64 = 60_000;
    let hour: i64 = 60 * minute;
    let day: i64 = 24 * hour;
    match timeframe.trim() {
        "1m" => Some(minute),
        "3m" => Some(3 * minute),
        "5m" => Some(5 * minute),
        "15m" => Some(15 * minute),
        "30m" => Some(30 * minute),
        "1h" => Some(hour),
        "2h" => Some(2 * hour),
        "4h" => Some(4 * hour),
        "6h" => Some(6 * hour),
        "8h" => Some(8 * hour),
        "12h" => Some(12 * hour),
        "1d" => Some(day),
        "3d" => Some(3 * day),
        "1w" => Some(7 * day),
        "1M" => Some(30 * day),
        _ => None,
    }
}

/// Non-negative duration between two millisecond timestamps. Clock skew
/// (finish before start) clamps to zero instead of going negative.
pub fn duration_ms(started_at_ms: i64, finished_at_ms: i64) -> i64 {
    finished_at_ms.saturating_sub(started_at_ms).max(0)
}

/// Throughput in candles per second; zero when duration is not positive.
pub fn candles_per_second(count: u64, duration_ms_value: i64) -> f64 {
    if duration_ms_value <= 0 {
        0.0
    } else {
        count as f64 * 1000.0 / duration_ms_value as f64
    }
}

/// True when a field key looks like it carries a credential.
pub fn is_sensitive_key(key: &str) -> bool {
    let lowered = key.trim().to_ascii_lowercase().replace('-', "_");
    lowered.contains("api_key")
        || lowered.contains("apikey")
        || lowered.contains("secret")
        || lowered.contains("token")
        || lowered.contains("password")
        || lowered.contains("passwd")
        || lowered.contains("authorization")
        || lowered.contains("cookie")
        || lowered.contains("signature")
        || lowered.contains("private_key")
}

/// Sanitize a field key to lowercase alphanumerics and underscores.
pub fn sanitize_audit_key(key: &str) -> String {
    let mut out = String::new();
    for ch in key.trim().chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
        } else if !out.is_empty() && !out.ends_with('_') {
            out.push('_');
        }
    }
    while out.ends_with('_') {
        out.pop();
    }
    if out.is_empty() {
        "field".to_string()
    } else {
        out
    }
}

/// Sanitize a field value: redact sensitive keys, flatten whitespace and
/// control characters, trim, and truncate to [`MAX_FIELD_VALUE_CHARS`].
pub fn sanitize_audit_value(key: &str, value: &str) -> String {
    if is_sensitive_key(key) {
        return REDACTED_VALUE.to_string();
    }
    let cleaned: String = value
        .chars()
        .filter_map(|ch| match ch {
            '\n' | '\r' | '\t' => Some(' '),
            _ if ch.is_control() => None,
            _ => Some(ch),
        })
        .collect();
    let trimmed = cleaned.trim();
    if trimmed.chars().count() > MAX_FIELD_VALUE_CHARS {
        let keep = MAX_FIELD_VALUE_CHARS.saturating_sub(3);
        let mut out: String = trimmed.chars().take(keep).collect();
        out.push_str("...");
        out
    } else {
        trimmed.to_string()
    }
}

/// Escape a value for a `key=value` log line, quoting when needed.
pub fn escape_log_value(value: &str) -> String {
    let flattened: String = value
        .chars()
        .map(|ch| match ch {
            '\n' | '\r' | '\t' => ' ',
            _ => ch,
        })
        .collect();
    let has_separator = flattened
        .chars()
        .any(|ch| matches!(ch, ' ' | '=' | '"' | '\\'));
    let needs_quotes = flattened.is_empty() || has_separator;
    if !needs_quotes {
        return flattened;
    }
    let mut out = String::from("\"");
    for ch in flattened.chars() {
        if ch == '"' || ch == '\\' {
            out.push('\\');
        }
        out.push(ch);
    }
    out.push('"');
    out
}

/// Escape a value as one CSV cell, quoting when needed.
pub fn escape_csv_field(value: &str) -> String {
    let needs_quotes = value
        .chars()
        .any(|ch| matches!(ch, ',' | '"' | '\n' | '\r'));
    if !needs_quotes {
        return value.to_string();
    }
    let mut out = String::from("\"");
    for ch in value.chars() {
        if ch == '"' {
            out.push('"');
        }
        out.push(ch);
    }
    out.push('"');
    out
}

/// Escape a string for inclusion inside a JSON string literal.
pub fn escape_json_string(value: &str) -> String {
    let mut out = String::new();
    for ch in value.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            _ if (ch as u32) < 0x20 => {
                let code = ch as u32;
                out.push_str(&format!("\\u{code:04x}"));
            }
            _ => out.push(ch),
        }
    }
    out
}

/// Render a string as a complete JSON string literal, quotes included.
pub fn json_string(value: &str) -> String {
    format!("\"{}\"", escape_json_string(value))
}

/// FNV-1a 64-bit checksum of `canonical`, as 16 lowercase hex digits.
pub fn audit_checksum(canonical: &str) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in canonical.bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{hash:016x}")
}

/// Split a `key=value` log line into tokens, honouring double quotes and
/// backslash escapes inside them. Quotes are removed from the result.
pub fn split_log_tokens(line: &str) -> Vec<String> {
    let mut tokens: Vec<String> = Vec::new();
    let mut current = String::new();
    let mut in_quotes = false;
    let mut escaped = false;
    for ch in line.chars() {
        if escaped {
            current.push(ch);
            escaped = false;
        } else if in_quotes && ch == '\\' {
            escaped = true;
        } else if ch == '"' {
            in_quotes = !in_quotes;
        } else if ch == ' ' && !in_quotes {
            if !current.is_empty() {
                tokens.push(std::mem::take(&mut current));
            }
        } else {
            current.push(ch);
        }
    }
    if !current.is_empty() {
        tokens.push(current);
    }
    tokens
}

/// Extract one `key=value` value from a log line produced by
/// [`AuditRecord::to_log_line`].
pub fn extract_log_value(line: &str, key: &str) -> Option<String> {
    for token in split_log_tokens(line) {
        if let Some((token_key, token_value)) = token.split_once('=') {
            if token_key == key {
                return Some(token_value.to_string());
            }
        }
    }
    None
}

/// Build an audit record for one fetch event.
///
/// Consistency problems that do not prevent auditing (clock skew, counts
/// disagreeing with the outcome, missing error detail) are recorded in a
/// `warnings` field rather than failing the build.
pub fn build_fetch_record(
    seq: u64,
    input: &FetchAuditInput,
) -> Result<AuditRecord, AuditBuildError> {
    let symbol = normalize_symbol(&input.symbol)?;
    let timeframe = normalize_timeframe(&input.timeframe)?;
    check_open_range(input.first_open_time_ms, input.last_open_time_ms)?;

    let duration = duration_ms(input.started_at_ms, input.finished_at_ms);
    let outcome = input.outcome.as_str();
    let requested = input.requested_limit;
    let received = input.received_count;
    let summary =
        format!("fetch {symbol} {timeframe} {outcome} received={received} requested={requested}");

    let mut record = AuditRecord {
        seq,
        kind: AuditKind::Fetch,
        recorded_at_ms: input.finished_at_ms,
        symbol,
        timeframe: timeframe.clone(),
        outcome: outcome.to_string(),
        duration_ms: duration,
        summary,
        fields: Vec::new(),
        checksum: String::new(),
    };

    let source = if input.source.trim().is_empty() {
        "unknown"
    } else {
        input.source.trim()
    };
    record.set_field("source", source);
    record.set_field("requested_limit", &requested.to_string());
    record.set_field("received_count", &received.to_string());
    record.set_field(
        "first_open_time_ms",
        &optional_i64_text(input.first_open_time_ms),
    );
    record.set_field(
        "last_open_time_ms",
        &optional_i64_text(input.last_open_time_ms),
    );
    if let Some(status) = input.http_status {
        record.set_field("http_status", &status.to_string());
    }
    let rate = candles_per_second(u64::from(received), duration);
    record.set_field("received_per_second", &format!("{rate:.3}"));
    add_range_fields(
        &mut record,
        &timeframe,
        input.first_open_time_ms,
        input.last_open_time_ms,
        i64::from(received),
    );

    let mut warnings: Vec<String> = Vec::new();
    if input.finished_at_ms < input.started_at_ms {
        warnings.push("clock_skew".to_string());
    }
    if requested > 0 && received > requested {
        warnings.push("received_exceeds_requested".to_string());
    }
    if input.outcome == FetchOutcome::Success && received == 0 {
        warnings.push("success_with_zero_received".to_string());
    }
    if input.outcome == FetchOutcome::Partial && requested > 0 && received >= requested {
        warnings.push("partial_but_complete".to_string());
    }
    if input.outcome == FetchOutcome::Empty && received > 0 {
        warnings.push("empty_with_received".to_string());
    }
    let error_text = clean_error_text(input.error_message.as_deref());
    if input.outcome.is_failure() && error_text.is_none() {
        warnings.push("missing_error_detail".to_string());
    }
    if let Some(message) = error_text {
        record.set_field("error", message);
    }
    if !warnings.is_empty() {
        record.set_field("warnings", &warnings.join(","));
    }

    record.refresh_checksum();
    Ok(record)
}

/// Build an audit record for one replay event.
///
/// Consistency problems that do not prevent auditing are recorded in a
/// `warnings` field rather than failing the build.
pub fn build_replay_record(
    seq: u64,
    input: &ReplayAuditInput,
) -> Result<AuditRecord, AuditBuildError> {
    let symbol = normalize_symbol(&input.symbol)?;
    let timeframe = normalize_timeframe(&input.timeframe)?;
    if input.fast_period == 0 || input.slow_period <= input.fast_period {
        return Err(AuditBuildError::InvalidPeriods {
            fast: input.fast_period,
            slow: input.slow_period,
        });
    }
    check_open_range(input.first_open_time_ms, input.last_open_time_ms)?;

    let duration = duration_ms(input.started_at_ms, input.finished_at_ms);
    let outcome = input.outcome.as_str();
    let candles = input.candle_count;
    let signals = input.signal_count;
    let fast = input.fast_period;
    let slow = input.slow_period;
    let summary = format!(
        "replay {symbol} {timeframe} {outcome} candles={candles} signals={signals} \
         fast={fast} slow={slow}"
    );

    let mut record = AuditRecord {
        seq,
        kind: AuditKind::Replay,
        recorded_at_ms: input.finished_at_ms,
        symbol,
        timeframe: timeframe.clone(),
        outcome: outcome.to_string(),
        duration_ms: duration,
        summary,
        fields: Vec::new(),
        checksum: String::new(),
    };

    let strategy = if input.strategy.trim().is_empty() {
        "unknown"
    } else {
        input.strategy.trim()
    };
    record.set_field("strategy", strategy);
    record.set_field("fast_period", &fast.to_string());
    record.set_field("slow_period", &slow.to_string());
    record.set_field("candle_count", &candles.to_string());
    record.set_field("signal_count", &signals.to_string());
    record.set_field(
        "first_open_time_ms",
        &optional_i64_text(input.first_open_time_ms),
    );
    record.set_field(
        "last_open_time_ms",
        &optional_i64_text(input.last_open_time_ms),
    );
    let rate = candles_per_second(candles, duration);
    record.set_field("candles_per_second", &format!("{rate:.3}"));
    let candle_count_i64 = i64::try_from(candles).unwrap_or(i64::MAX);
    add_range_fields(
        &mut record,
        &timeframe,
        input.first_open_time_ms,
        input.last_open_time_ms,
        candle_count_i64,
    );

    let mut warnings: Vec<String> = Vec::new();
    if input.finished_at_ms < input.started_at_ms {
        warnings.push("clock_skew".to_string());
    }
    if input.outcome == ReplayOutcome::Completed && candles == 0 {
        warnings.push("completed_with_zero_candles".to_string());
    }
    if input.outcome == ReplayOutcome::CompletedNoSignals && signals > 0 {
        warnings.push("no_signals_but_signals_present".to_string());
    }
    if input.outcome == ReplayOutcome::EmptyInput && candles > 0 {
        warnings.push("empty_input_with_candles".to_string());
    }
    if signals > candles {
        warnings.push("signals_exceed_candles".to_string());
    }
    let error_text = clean_error_text(input.error_message.as_deref());
    if input.outcome.is_failure() && error_text.is_none() {
        warnings.push("missing_error_detail".to_string());
    }
    if let Some(message) = error_text {
        record.set_field("error", message);
    }
    if !warnings.is_empty() {
        record.set_field("warnings", &warnings.join(","));
    }

    record.refresh_checksum();
    Ok(record)
}

/// Reject an inverted first/last open-time range.
pub fn check_open_range(
    first_open_time_ms: Option<i64>,
    last_open_time_ms: Option<i64>,
) -> Result<(), AuditBuildError> {
    if let (Some(first), Some(last)) = (first_open_time_ms, last_open_time_ms) {
        if last < first {
            return Err(AuditBuildError::TimeRangeInverted {
                first_open_time_ms: first,
                last_open_time_ms: last,
            });
        }
    }
    Ok(())
}

/// Render an optional timestamp as digits or `none`.
pub fn optional_i64_text(value: Option<i64>) -> String {
    match value {
        Some(number) => number.to_string(),
        None => "none".to_string(),
    }
}

/// Trim an optional error message, treating blank text as absent.
pub fn clean_error_text(message: Option<&str>) -> Option<&str> {
    message.map(str::trim).filter(|text| !text.is_empty())
}

/// Add range span, expected candle count, and missing estimate fields
/// when both open times and the timeframe length are known.
pub fn add_range_fields(
    record: &mut AuditRecord,
    timeframe: &str,
    first_open_time_ms: Option<i64>,
    last_open_time_ms: Option<i64>,
    actual_count: i64,
) {
    if let (Some(first), Some(last), Some(interval)) = (
        first_open_time_ms,
        last_open_time_ms,
        timeframe_to_ms(timeframe),
    ) {
        let span = last.saturating_sub(first).max(0);
        record.set_field("range_span_ms", &span.to_string());
        if interval > 0 {
            let expected = span.checked_div(interval).unwrap_or(0).saturating_add(1);
            let missing = expected.saturating_sub(actual_count).max(0);
            record.set_field("expected_count", &expected.to_string());
            record.set_field("missing_estimate", &missing.to_string());
        }
    }
}

/// Aggregate a slice of records into an [`AuditSummary`].
pub fn summarize_records(records: &[AuditRecord]) -> AuditSummary {
    let mut summary = AuditSummary::default();
    for record in records {
        summary.total = summary.total.saturating_add(1);
        match record.kind {
            AuditKind::Fetch => summary.fetch_count = summary.fetch_count.saturating_add(1),
            AuditKind::Replay => summary.replay_count = summary.replay_count.saturating_add(1),
        }
        match record.outcome.as_str() {
            "success" | "partial" | "completed" | "completed_no_signals" => {
                summary.success_count = summary.success_count.saturating_add(1);
            }
            "failed" | "refused" | "aborted" => {
                summary.failure_count = summary.failure_count.saturating_add(1);
            }
            "empty" | "empty_input" => {
                summary.empty_count = summary.empty_count.saturating_add(1);
            }
            _ => {}
        }
        let updated_total = summary
            .total_duration_ms
            .saturating_add(record.duration_ms.max(0));
        summary.total_duration_ms = updated_total;
        summary.max_duration_ms = summary.max_duration_ms.max(record.duration_ms);
    }
    summary
}

/// Records of one kind, in original order.
pub fn filter_by_kind<'a>(records: &'a [AuditRecord], kind: AuditKind) -> Vec<&'a AuditRecord> {
    records
        .iter()
        .filter(|record| record.kind == kind)
        .collect()
}

/// Records for one symbol (compared case-insensitively), in original order.
pub fn filter_by_symbol<'a>(records: &'a [AuditRecord], symbol: &str) -> Vec<&'a AuditRecord> {
    let wanted = symbol.trim().to_ascii_uppercase();
    records
        .iter()
        .filter(|record| record.symbol == wanted)
        .collect()
}

/// How many records carry exactly this outcome label.
pub fn count_by_outcome(records: &[AuditRecord], outcome: &str) -> u64 {
    let count = records
        .iter()
        .filter(|record| record.outcome == outcome)
        .count();
    u64::try_from(count).unwrap_or(u64::MAX)
}

/// Render records as newline-joined log lines; empty input renders empty.
pub fn format_records_log(records: &[AuditRecord]) -> String {
    records
        .iter()
        .map(AuditRecord::to_log_line)
        .collect::<Vec<String>>()
        .join("\n")
}

/// Render records as CSV with the header line first.
pub fn format_records_csv(records: &[AuditRecord]) -> String {
    let mut out = String::from(AUDIT_CSV_HEADER);
    for record in records {
        out.push('\n');
        out.push_str(&record.to_csv_row());
    }
    out
}

/// Render records as a JSON array of record objects.
pub fn format_records_json_array(records: &[AuditRecord]) -> String {
    let body = records
        .iter()
        .map(AuditRecord::to_json)
        .collect::<Vec<String>>()
        .join(",");
    format!("[{body}]")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_fetch() -> FetchAuditInput {
        FetchAuditInput::new("BTCUSDT", "15m")
            .with_counts(100, 100)
            .with_times(1_000, 1_500)
            .with_open_range(Some(0), Some(99 * 900_000))
            .with_outcome(FetchOutcome::Success)
            .with_http_status(Some(200))
    }

    fn sample_replay() -> ReplayAuditInput {
        ReplayAuditInput::new("BTCUSDT", "15m")
            .with_counts(100, 3)
            .with_times(2_000, 2_250)
            .with_open_range(Some(0), Some(99 * 900_000))
            .with_outcome(ReplayOutcome::Completed)
    }

    #[test]
    fn fetch_record_has_fields_summary_and_valid_checksum() {
        let record = build_fetch_record(1, &sample_fetch()).expect("fetch record builds");
        assert_eq!(record.kind, AuditKind::Fetch);
        assert_eq!(record.symbol, "BTCUSDT");
        assert_eq!(record.timeframe, "15m");
        assert_eq!(record.duration_ms, 500);
        assert_eq!(record.field("source"), Some("testnet-fixture"));
        assert_eq!(record.field("received_count"), Some("100"));
        assert_eq!(record.field("http_status"), Some("200"));
        assert_eq!(record.field("expected_count"), Some("100"));
        assert_eq!(record.field("missing_estimate"), Some("0"));
        assert!(!record.has_field("warnings"));
        assert!(record.verify_checksum());
        assert!(record.summary.contains("received=100"));
        assert!(record.human_line().starts_with("#1 [fetch]"));
    }

    #[test]
    fn replay_record_uses_default_ma_periods() {
        let input = sample_replay();
        assert_eq!(input.fast_period, 9);
        assert_eq!(input.slow_period, 21);
        let record = build_replay_record(7, &input).expect("replay record builds");
        assert_eq!(record.seq, 7);
        assert_eq!(record.field("strategy"), Some("ma-crossover"));
        assert_eq!(record.field("fast_period"), Some("9"));
        assert_eq!(record.field("slow_period"), Some("21"));
        assert_eq!(record.field("signal_count"), Some("3"));
        assert!(record.verify_checksum());
        let rate: f64 = record
            .field("candles_per_second")
            .expect("rate field present")
            .parse()
            .expect("rate parses");
        assert!((rate - 400.0).abs() < 0.001);
    }

    #[test]
    fn invalid_inputs_are_rejected_without_panicking() {
        assert_eq!(
            build_fetch_record(1, &FetchAuditInput::new("", "15m")),
            Err(AuditBuildError::EmptySymbol)
        );
        assert!(matches!(
            build_fetch_record(1, &FetchAuditInput::new("BTC USDT!", "15m")),
            Err(AuditBuildError::InvalidSymbol(_))
        ));
        assert_eq!(
            build_fetch_record(1, &FetchAuditInput::new("BTCUSDT", "")),
            Err(AuditBuildError::EmptyTimeframe)
        );
        assert!(matches!(
            build_fetch_record(1, &FetchAuditInput::new("BTCUSDT", "7m")),
            Err(AuditBuildError::InvalidTimeframe(_))
        ));
        let bad_periods = sample_replay().with_periods(21, 9);
        assert_eq!(
            build_replay_record(1, &bad_periods),
            Err(AuditBuildError::InvalidPeriods { fast: 21, slow: 9 })
        );
        let inverted = sample_fetch().with_open_range(Some(10), Some(5));
        assert!(matches!(
            build_fetch_record(1, &inverted),
            Err(AuditBuildError::TimeRangeInverted { .. })
        ));
    }

    #[test]
    fn builder_assigns_sequence_and_chains_checksums() {
        let mut builder = AuditRecordBuilder::new();
        assert!(builder.is_fresh());
        assert_eq!(builder.peek_seq(), 1);
        let first = builder.fetch(&sample_fetch()).expect("first builds");
        let second = builder.replay(&sample_replay()).expect("second builds");
        assert_eq!(first.seq, 1);
        assert_eq!(second.seq, 2);
        assert!(!first.has_field("prev_checksum"));
        assert_eq!(second.field("prev_checksum"), Some(first.checksum.as_str()));
        assert!(first.verify_checksum());
        assert!(second.verify_checksum());
        assert_eq!(builder.last_checksum(), second.checksum.as_str());
        builder.reset();
        assert!(builder.is_fresh());
        assert_eq!(builder.peek_seq(), 1);
    }

    #[test]
    fn sensitive_values_are_redacted_and_output_is_escaped() {
        let field = AuditField::new("api_key", "should-not-appear");
        assert_eq!(field.value, REDACTED_VALUE);
        assert!(is_sensitive_key("X-Api-Key"));
        assert!(!is_sensitive_key("symbol"));
        assert_eq!(escape_csv_field("a,\"b\""), "\"a,\"\"b\"\"\"");
        assert_eq!(escape_json_string("a\"b\nc"), "a\\\"b\\nc");
        assert_eq!(json_string("plain"), "\"plain\"");
        let mut record = build_fetch_record(1, &sample_fetch()).expect("record builds");
        record.set_field("note", "hello world = test");
        record.refresh_checksum();
        let line = record.to_log_line();
        assert_eq!(
            extract_log_value(&line, "note").as_deref(),
            Some("hello world = test")
        );
        assert_eq!(
            extract_log_value(&line, "symbol").as_deref(),
            Some("BTCUSDT")
        );
        assert_eq!(extract_log_value(&line, "missing"), None);
        let json = record.to_json();
        assert!(json.starts_with("{\"seq\":1,"));
        assert!(json.contains("\"kind\":\"fetch\""));
    }

    #[test]
    fn warnings_capture_inconsistencies_and_clock_skew() {
        let input = FetchAuditInput::new("ethusdt", "15m")
            .with_counts(10, 12)
            .with_times(5_000, 4_000)
            .with_outcome(FetchOutcome::Failed);
        let record = build_fetch_record(3, &input).expect("record builds");
        assert_eq!(record.symbol, "ETHUSDT");
        assert_eq!(record.duration_ms, 0);
        let warnings = record.field("warnings").expect("warnings present");
        assert!(warnings.contains("clock_skew"));
        assert!(warnings.contains("received_exceeds_requested"));
        assert!(warnings.contains("missing_error_detail"));
        let failed = FetchAuditInput::new("BTCUSDT", "15m")
            .with_outcome(FetchOutcome::Refused)
            .with_error(Some("live endpoint refused"));
        let refused = build_fetch_record(4, &failed).expect("record builds");
        assert_eq!(refused.field("error"), Some("live endpoint refused"));
        assert!(!refused.has_field("warnings"));
    }

    #[test]
    fn summary_and_filters_aggregate_records() {
        let mut builder = AuditRecordBuilder::new();
        let records = vec![
            builder.fetch(&sample_fetch()).expect("fetch builds"),
            builder.replay(&sample_replay()).expect("replay builds"),
            builder
                .fetch(
                    &FetchAuditInput::new("ETHUSDT", "15m")
                        .with_times(0, 100)
                        .with_outcome(FetchOutcome::Empty),
                )
                .expect("empty fetch builds"),
        ];
        let summary = summarize_records(&records);
        assert_eq!(summary.total, 3);
        assert_eq!(summary.len(), 3);
        assert!(!summary.is_empty());
        assert_eq!(summary.fetch_count, 2);
        assert_eq!(summary.replay_count, 1);
        assert_eq!(summary.success_count, 2);
        assert_eq!(summary.empty_count, 1);
        assert_eq!(summary.failure_count, 0);
        assert_eq!(summary.max_duration_ms, 500);
        assert!((summary.success_rate() - 2.0 / 3.0).abs() < 1e-9);
        assert!((summary.average_duration_ms() - 850.0 / 3.0).abs() < 1e-9);
        assert_eq!(filter_by_kind(&records, AuditKind::Fetch).len(), 2);
        assert_eq!(filter_by_symbol(&records, "btcusdt").len(), 2);
        assert_eq!(count_by_outcome(&records, "success"), 1);
        assert_eq!(count_by_outcome(&records, "nope"), 0);
    }

    #[test]
    fn empty_and_malformed_inputs_are_safe() {
        assert_eq!(format_records_log(&[]), "");
        assert_eq!(format_records_csv(&[]), AUDIT_CSV_HEADER);
        assert_eq!(format_records_json_array(&[]), "[]");
        let summary = summarize_records(&[]);
        assert!(summary.is_empty());
        assert!((summary.success_rate() - 0.0).abs() < 1e-9);
        assert!((summary.average_duration_ms() - 0.0).abs() < 1e-9);
        assert_eq!(extract_log_value("", "seq"), None);
        assert_eq!(split_log_tokens("   ").len(), 0);
        assert_eq!(duration_ms(10, 5), 0);
        assert!((candles_per_second(10, 0) - 0.0).abs() < 1e-9);
        assert_eq!(timeframe_to_ms("15m"), Some(900_000));
        assert_eq!(timeframe_to_ms("bogus"), None);
        let long_value = "é".repeat(500);
        let sanitized = sanitize_audit_value("note", &long_value);
        assert_eq!(sanitized.chars().count(), MAX_FIELD_VALUE_CHARS);
        assert!(sanitized.ends_with("..."));
        let default_record = AuditRecord::default();
        assert!(default_record.is_empty());
        assert!(!default_record.verify_checksum());
    }

    #[test]
    fn labels_round_trip_and_csv_shape_is_stable() {
        for kind in AuditKind::all() {
            assert_eq!(AuditKind::from_label(kind.as_str()), Some(kind));
        }
        for outcome in FetchOutcome::all() {
            assert_eq!(FetchOutcome::from_label(outcome.as_str()), Some(outcome));
        }
        for outcome in ReplayOutcome::all() {
            assert_eq!(ReplayOutcome::from_label(outcome.as_str()), Some(outcome));
        }
        assert_eq!(FetchOutcome::from_label("bogus"), None);
        let record = build_fetch_record(1, &sample_fetch()).expect("record builds");
        let csv = format_records_csv(std::slice::from_ref(&record));
        let mut lines = csv.lines();
        assert_eq!(lines.next(), Some(AUDIT_CSV_HEADER));
        let row = lines.next().expect("row present");
        assert!(row.starts_with("1,fetch,1500,BTCUSDT,15m,success,500,"));
        assert_eq!(lines.next(), None);
        let json_array = format_records_json_array(std::slice::from_ref(&record));
        assert!(json_array.starts_with("[{\"seq\":1,"));
        assert!(json_array.ends_with("}]"));
    }
}
