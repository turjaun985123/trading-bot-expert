//! Config value validation rules for Trading Bot Expert.
//!
//! This module is deliberately market-agnostic and dependency-free. It
//! validates raw configuration values (ranges, percentages, symbols,
//! timeouts, endpoints, and cross-field combinations) and reports every
//! problem it finds instead of stopping at the first one, so a user fixing
//! a config file sees the full list in one pass.
//!
//! Security posture for this step of the project:
//!
//! * Only the Binance Spot **testnet** endpoint is accepted; live hosts
//!   are rejected by name and by an allow-list.
//! * Live trading must be disabled and testnet mode must be enabled.
//! * Secrets must never live in plain config values: fields whose names
//!   look like credentials, and values that look like API keys, are
//!   rejected. No API keys are needed at this stage at all.
//!
//! Nothing here performs network I/O, reads files, or makes any claim
//! about trading outcomes. Validation only answers "is this value shaped
//! sanely?", never "will this strategy make money?".

use std::fmt;

/// The only Binance host accepted at this stage (Spot testnet).
pub const TESTNET_HOST: &str = "testnet.binance.vision";

/// Host names that indicate a live (real-money) endpoint.
pub const LIVE_HOSTS: &[&str] = &[
    "api.binance.com",
    "api1.binance.com",
    "api2.binance.com",
    "api3.binance.com",
    "api4.binance.com",
    "api.binance.us",
    "fapi.binance.com",
    "dapi.binance.com",
];

/// Timeframe lengths, in seconds, accepted by the core.
pub const ALLOWED_TIMEFRAME_SECS: &[u64] = &[60, 180, 300, 900, 1_800, 3_600, 14_400, 86_400];

/// Upper bound for retry counts; more retries than this hides outages.
pub const MAX_RETRIES_LIMIT: u32 = 10;

/// Upper bound for simultaneously open positions in a sane config.
pub const MAX_OPEN_POSITIONS_LIMIT: u32 = 100;

/// Shortest accepted poll interval, in milliseconds.
pub const MIN_POLL_INTERVAL_MS: u64 = 250;

/// Longest accepted poll interval, in milliseconds (one hour).
pub const MAX_POLL_INTERVAL_MS: u64 = 3_600_000;

/// Shortest accepted request timeout, in milliseconds.
pub const MIN_TIMEOUT_MS: u64 = 100;

/// Longest accepted request timeout, in milliseconds (two minutes).
pub const MAX_TIMEOUT_MS: u64 = 120_000;

/// Maximum length of a free-text config value such as a label.
pub const MAX_TEXT_LEN: usize = 256;

/// Machine-readable category of a validation problem.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ErrorCode {
    /// A required value was empty or only whitespace.
    Empty,
    /// A value exceeded its maximum length.
    TooLong,
    /// A numeric value fell outside its allowed range.
    OutOfRange,
    /// A floating-point value was NaN or infinite.
    NotFinite,
    /// The range definition itself was inverted (min greater than max).
    InvalidRangeDefinition,
    /// A symbol did not match the expected shape.
    InvalidSymbol,
    /// A timeframe is not one of the supported lengths.
    InvalidTimeframe,
    /// An endpoint URL was malformed or used a forbidden scheme/host.
    InvalidEndpoint,
    /// A live-trading endpoint or flag was present in a testnet build.
    LiveTradingForbidden,
    /// A value looked like a credential embedded in plain config.
    EmbeddedSecret,
    /// Two individually valid fields contradict each other.
    CrossFieldConflict,
}

impl ErrorCode {
    /// Stable short name, suitable for logs and config error output.
    pub fn as_str(&self) -> &'static str {
        match self {
            ErrorCode::Empty => "empty",
            ErrorCode::TooLong => "too_long",
            ErrorCode::OutOfRange => "out_of_range",
            ErrorCode::NotFinite => "not_finite",
            ErrorCode::InvalidRangeDefinition => "invalid_range_definition",
            ErrorCode::InvalidSymbol => "invalid_symbol",
            ErrorCode::InvalidTimeframe => "invalid_timeframe",
            ErrorCode::InvalidEndpoint => "invalid_endpoint",
            ErrorCode::LiveTradingForbidden => "live_trading_forbidden",
            ErrorCode::EmbeddedSecret => "embedded_secret",
            ErrorCode::CrossFieldConflict => "cross_field_conflict",
        }
    }
}

impl fmt::Display for ErrorCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// One validation problem, tied to the config field that caused it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FieldError {
    /// Name of the config field, e.g. `"max_position_pct"`.
    pub field: String,
    /// Machine-readable category.
    pub code: ErrorCode,
    /// Human-readable explanation, safe to show to the user.
    pub message: String,
}

impl FieldError {
    /// Creates a field error from any string-like field and message.
    pub fn new(field: impl Into<String>, code: ErrorCode, message: impl Into<String>) -> Self {
        Self {
            field: field.into(),
            code,
            message: message.into(),
        }
    }
}

impl fmt::Display for FieldError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} [{}]: {}", self.field, self.code, self.message)
    }
}

impl std::error::Error for FieldError {}

/// The collected result of validating a whole config.
///
/// Errors block startup. Warnings describe combinations that are legal
/// but probably unintended (for example a take-profit tighter than the
/// stop-loss); they are reported but do not block.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ValidationReport {
    /// Blocking problems.
    pub errors: Vec<FieldError>,
    /// Non-blocking concerns.
    pub warnings: Vec<FieldError>,
}

impl ValidationReport {
    /// Creates an empty (valid) report.
    pub fn new() -> Self {
        Self::default()
    }

    /// True when there are no blocking errors.
    pub fn is_valid(&self) -> bool {
        self.errors.is_empty()
    }

    /// True when there is at least one warning.
    pub fn has_warnings(&self) -> bool {
        !self.warnings.is_empty()
    }

    /// Number of blocking errors.
    pub fn error_count(&self) -> usize {
        self.errors.len()
    }

    /// Number of warnings.
    pub fn warning_count(&self) -> usize {
        self.warnings.len()
    }

    /// True when there are neither errors nor warnings.
    pub fn is_empty(&self) -> bool {
        self.errors.is_empty() && self.warnings.is_empty()
    }

    /// Appends a blocking error.
    pub fn add_error(&mut self, error: FieldError) {
        self.errors.push(error);
    }

    /// Appends a non-blocking warning.
    pub fn add_warning(&mut self, warning: FieldError) {
        self.warnings.push(warning);
    }

    /// Records the outcome of a single check: `Err` becomes an error.
    pub fn record(&mut self, result: Result<(), FieldError>) {
        if let Err(error) = result {
            self.errors.push(error);
        }
    }

    /// Merges another report into this one, preserving order.
    pub fn merge(&mut self, other: ValidationReport) {
        self.errors.extend(other.errors);
        self.warnings.extend(other.warnings);
    }

    /// All errors recorded against one field name.
    pub fn errors_for_field(&self, field: &str) -> Vec<&FieldError> {
        self.errors.iter().filter(|e| e.field == field).collect()
    }

    /// One-line summary, e.g. `"2 error(s), 1 warning(s)"`.
    pub fn summary(&self) -> String {
        format!(
            "{} error(s), {} warning(s)",
            self.error_count(),
            self.warning_count()
        )
    }
}

/// Accumulating validator: run checks, then call [`Validator::finish`].
#[derive(Debug, Clone, Default)]
pub struct Validator {
    /// Report being built up by the checks.
    pub report: ValidationReport,
}

impl Validator {
    /// Creates a validator with an empty report.
    pub fn new() -> Self {
        Self::default()
    }

    /// Checks that a text value is present.
    pub fn check_non_empty(&mut self, field: &str, value: &str) -> &mut Self {
        self.report.record(validate_non_empty(field, value));
        self
    }

    /// Checks that a float lies within an inclusive range.
    pub fn check_range_f64(&mut self, field: &str, value: f64, min: f64, max: f64) -> &mut Self {
        self.report
            .record(validate_range_f64(field, value, min, max));
        self
    }

    /// Checks that an unsigned integer lies within an inclusive range.
    pub fn check_range_u64(&mut self, field: &str, value: u64, min: u64, max: u64) -> &mut Self {
        self.report
            .record(validate_range_u64(field, value, min, max));
        self
    }

    /// Checks that a value is a sane percentage.
    pub fn check_percentage(&mut self, field: &str, value: f64, allow_zero: bool) -> &mut Self {
        self.report
            .record(validate_percentage(field, value, allow_zero));
        self
    }

    /// Checks that a value is a well-shaped trading symbol.
    pub fn check_symbol(&mut self, field: &str, value: &str) -> &mut Self {
        self.report.record(validate_symbol(field, value));
        self
    }

    /// Checks that an endpoint is the allowed testnet endpoint.
    pub fn check_endpoint(&mut self, field: &str, value: &str) -> &mut Self {
        self.report.record(validate_testnet_endpoint(field, value));
        self
    }

    /// Adds a warning directly.
    pub fn warn(&mut self, field: &str, code: ErrorCode, message: impl Into<String>) -> &mut Self {
        self.report
            .add_warning(FieldError::new(field, code, message));
        self
    }

    /// Consumes the validator and returns the accumulated report.
    pub fn finish(self) -> ValidationReport {
        self.report
    }
}

/// Rejects empty or whitespace-only text.
pub fn validate_non_empty(field: &str, value: &str) -> Result<(), FieldError> {
    if value.trim().is_empty() {
        return Err(FieldError::new(
            field,
            ErrorCode::Empty,
            "value must not be empty",
        ));
    }
    Ok(())
}

/// Rejects text longer than `max_len` characters.
pub fn validate_max_len(field: &str, value: &str, max_len: usize) -> Result<(), FieldError> {
    let len = value.chars().count();
    if len > max_len {
        return Err(FieldError::new(
            field,
            ErrorCode::TooLong,
            format!("value is {len} characters, maximum is {max_len}"),
        ));
    }
    Ok(())
}

/// Rejects non-finite floats (NaN and infinities).
pub fn validate_finite(field: &str, value: f64) -> Result<(), FieldError> {
    if !value.is_finite() {
        return Err(FieldError::new(
            field,
            ErrorCode::NotFinite,
            "value must be a finite number",
        ));
    }
    Ok(())
}

/// Checks an inclusive float range. Bounds are compared exactly; callers
/// wanting tolerance should widen the bounds themselves.
pub fn validate_range_f64(field: &str, value: f64, min: f64, max: f64) -> Result<(), FieldError> {
    validate_finite(field, value)?;
    if !min.is_finite() || !max.is_finite() || min > max {
        return Err(FieldError::new(
            field,
            ErrorCode::InvalidRangeDefinition,
            format!("range [{min}, {max}] is not a valid finite range"),
        ));
    }
    if value < min || value > max {
        return Err(FieldError::new(
            field,
            ErrorCode::OutOfRange,
            format!("value {value} is outside [{min}, {max}]"),
        ));
    }
    Ok(())
}

/// Checks an inclusive unsigned-integer range.
pub fn validate_range_u64(field: &str, value: u64, min: u64, max: u64) -> Result<(), FieldError> {
    if min > max {
        return Err(FieldError::new(
            field,
            ErrorCode::InvalidRangeDefinition,
            format!("range [{min}, {max}] is inverted"),
        ));
    }
    if value < min || value > max {
        return Err(FieldError::new(
            field,
            ErrorCode::OutOfRange,
            format!("value {value} is outside [{min}, {max}]"),
        ));
    }
    Ok(())
}

/// Checks an inclusive signed-integer range.
pub fn validate_range_i64(field: &str, value: i64, min: i64, max: i64) -> Result<(), FieldError> {
    if min > max {
        return Err(FieldError::new(
            field,
            ErrorCode::InvalidRangeDefinition,
            format!("range [{min}, {max}] is inverted"),
        ));
    }
    if value < min || value > max {
        return Err(FieldError::new(
            field,
            ErrorCode::OutOfRange,
            format!("value {value} is outside [{min}, {max}]"),
        ));
    }
    Ok(())
}

/// Checks a percentage in `[0, 100]`, or `(0, 100]` when zero is banned.
pub fn validate_percentage(field: &str, value: f64, allow_zero: bool) -> Result<(), FieldError> {
    validate_finite(field, value)?;
    if value < 0.0 || value > 100.0 {
        return Err(FieldError::new(
            field,
            ErrorCode::OutOfRange,
            format!("percentage {value} is outside [0, 100]"),
        ));
    }
    if !allow_zero && value == 0.0 {
        return Err(FieldError::new(
            field,
            ErrorCode::OutOfRange,
            "percentage must be greater than zero",
        ));
    }
    Ok(())
}

/// Checks a fraction in `[0, 1]`, or `(0, 1]` when zero is banned.
pub fn validate_fraction(field: &str, value: f64, allow_zero: bool) -> Result<(), FieldError> {
    validate_finite(field, value)?;
    if value < 0.0 || value > 1.0 {
        return Err(FieldError::new(
            field,
            ErrorCode::OutOfRange,
            format!("fraction {value} is outside [0, 1]"),
        ));
    }
    if !allow_zero && value == 0.0 {
        return Err(FieldError::new(
            field,
            ErrorCode::OutOfRange,
            "fraction must be greater than zero",
        ));
    }
    Ok(())
}

/// Checks that a float is strictly positive and finite.
pub fn validate_positive_f64(field: &str, value: f64) -> Result<(), FieldError> {
    validate_finite(field, value)?;
    if value <= 0.0 {
        return Err(FieldError::new(
            field,
            ErrorCode::OutOfRange,
            format!("value {value} must be greater than zero"),
        ));
    }
    Ok(())
}

/// Checks that a float is zero or positive and finite.
pub fn validate_non_negative_f64(field: &str, value: f64) -> Result<(), FieldError> {
    validate_finite(field, value)?;
    if value < 0.0 {
        return Err(FieldError::new(
            field,
            ErrorCode::OutOfRange,
            format!("value {value} must not be negative"),
        ));
    }
    Ok(())
}

/// Checks a TCP/UDP port given as a wider integer so out-of-range input
/// from a config file is caught instead of wrapping.
pub fn validate_port(field: &str, value: u32) -> Result<(), FieldError> {
    validate_range_u64(field, u64::from(value), 1, 65_535)
}

/// Checks a timeout in milliseconds against the global sane bounds.
pub fn validate_timeout_ms(field: &str, value: u64) -> Result<(), FieldError> {
    validate_range_u64(field, value, MIN_TIMEOUT_MS, MAX_TIMEOUT_MS)
}

/// True when `value` looks like a trading symbol: 5-20 characters of
/// uppercase ASCII letters and digits, starting with a letter.
///
/// Examples of the intended shape are `BTCUSDT` and `ETHUSDT`. This is a
/// shape check only; it does not claim the pair exists on any venue.
pub fn is_valid_symbol(value: &str) -> bool {
    let len = value.len();
    if !(5..=20).contains(&len) {
        return false;
    }
    let first_ok = value.chars().next().is_some_and(|c| c.is_ascii_uppercase());
    if !first_ok {
        return false;
    }
    value
        .chars()
        .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
}

/// Field-aware version of [`is_valid_symbol`].
pub fn validate_symbol(field: &str, value: &str) -> Result<(), FieldError> {
    validate_non_empty(field, value)?;
    if !is_valid_symbol(value) {
        return Err(FieldError::new(
            field,
            ErrorCode::InvalidSymbol,
            format!("symbol {value:?} must be 5-20 uppercase letters/digits"),
        ));
    }
    Ok(())
}

/// True when `secs` is one of the supported timeframe lengths.
pub fn is_allowed_timeframe(secs: u64) -> bool {
    ALLOWED_TIMEFRAME_SECS.contains(&secs)
}

/// Field-aware version of [`is_allowed_timeframe`].
pub fn validate_timeframe_secs(field: &str, secs: u64) -> Result<(), FieldError> {
    if !is_allowed_timeframe(secs) {
        return Err(FieldError::new(
            field,
            ErrorCode::InvalidTimeframe,
            format!("timeframe {secs}s is not supported"),
        ));
    }
    Ok(())
}

/// Extracts the host from an `https://host[:port][/path]` URL without any
/// URL-parsing dependency. Returns `None` for anything malformed.
pub fn extract_https_host(url: &str) -> Option<&str> {
    let rest = url.strip_prefix("https://")?;
    if rest.is_empty() || rest.contains(char::is_whitespace) {
        return None;
    }
    // Credentials in a URL (user:pass@host) are never acceptable here.
    let authority = rest.split('/').next()?;
    if authority.is_empty() || authority.contains('@') {
        return None;
    }
    let host = authority.split(':').next()?;
    if host.is_empty() {
        return None;
    }
    Some(host)
}

/// True when `host` is a known live-trading host.
pub fn is_live_host(host: &str) -> bool {
    LIVE_HOSTS
        .iter()
        .any(|live| live.eq_ignore_ascii_case(host))
}

/// Validates that an endpoint is exactly the allowed testnet endpoint.
///
/// Rules: must be `https`, must not embed credentials, must not point at
/// a live host, and the host must be [`TESTNET_HOST`]. A path suffix such
/// as `/api` is allowed.
pub fn validate_testnet_endpoint(field: &str, url: &str) -> Result<(), FieldError> {
    validate_non_empty(field, url)?;
    if url.starts_with("http://") {
        return Err(FieldError::new(
            field,
            ErrorCode::InvalidEndpoint,
            "endpoint must use https, not http",
        ));
    }
    let host = match extract_https_host(url) {
        Some(host) => host,
        None => {
            return Err(FieldError::new(
                field,
                ErrorCode::InvalidEndpoint,
                "endpoint must be an https URL without embedded credentials",
            ));
        }
    };
    if is_live_host(host) {
        return Err(FieldError::new(
            field,
            ErrorCode::LiveTradingForbidden,
            format!("live endpoint host {host} is forbidden in this build"),
        ));
    }
    if !host.eq_ignore_ascii_case(TESTNET_HOST) {
        return Err(FieldError::new(
            field,
            ErrorCode::InvalidEndpoint,
            format!("endpoint host must be {TESTNET_HOST}, got {host}"),
        ));
    }
    Ok(())
}

/// True when a field name suggests it holds a credential.
pub fn is_secret_field_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    [
        "api_key",
        "apikey",
        "api_secret",
        "secret",
        "password",
        "passwd",
        "private_key",
        "access_token",
        "auth_token",
        "seed_phrase",
        "mnemonic",
    ]
    .iter()
    .any(|needle| lower.contains(needle))
}

/// Heuristic: true when a value looks like an API key rather than a
/// normal config value (32-128 alphanumeric characters mixing letters
/// and digits). This is a safety net, not a proof either way.
pub fn looks_like_api_key(value: &str) -> bool {
    let len = value.len();
    if !(32..=128).contains(&len) {
        return false;
    }
    if !value.chars().all(|c| c.is_ascii_alphanumeric()) {
        return false;
    }
    let has_digit = value.chars().any(|c| c.is_ascii_digit());
    let has_letter = value.chars().any(|c| c.is_ascii_alphabetic());
    has_digit && has_letter
}

/// Rejects credentials embedded in plain config values.
///
/// A non-empty value under a secret-looking field name is always an
/// error, and any value that looks like an API key is an error wherever
/// it appears. Secrets belong in a dedicated secret store, and this
/// stage of the project needs no keys at all.
pub fn validate_no_embedded_secret(field: &str, value: &str) -> Result<(), FieldError> {
    if is_secret_field_name(field) && !value.trim().is_empty() {
        return Err(FieldError::new(
            field,
            ErrorCode::EmbeddedSecret,
            "credentials must not be stored in plain config",
        ));
    }
    if looks_like_api_key(value.trim()) {
        return Err(FieldError::new(
            field,
            ErrorCode::EmbeddedSecret,
            "value looks like an API key; remove it from plain config",
        ));
    }
    Ok(())
}

/// Enforces the testnet-only posture of this build.
pub fn validate_live_trading_disabled(live_trading: bool, testnet: bool) -> Result<(), FieldError> {
    if live_trading {
        return Err(FieldError::new(
            "live_trading",
            ErrorCode::LiveTradingForbidden,
            "live trading is disabled in this build; testnet only",
        ));
    }
    if !testnet {
        return Err(FieldError::new(
            "testnet",
            ErrorCode::LiveTradingForbidden,
            "testnet mode must be enabled in this build",
        ));
    }
    Ok(())
}

/// Risk-limit values from config, all percentages of account equity.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RiskLimits {
    /// Largest share of equity a single position may use, in percent.
    pub max_position_pct: f64,
    /// Daily loss, in percent, at which trading must stop.
    pub max_daily_loss_pct: f64,
    /// Stop-loss distance, in percent.
    pub stop_loss_pct: f64,
    /// Take-profit distance, in percent.
    pub take_profit_pct: f64,
    /// Maximum number of simultaneously open positions.
    pub max_open_positions: u32,
}

impl Default for RiskLimits {
    fn default() -> Self {
        Self {
            max_position_pct: 10.0,
            max_daily_loss_pct: 3.0,
            stop_loss_pct: 2.0,
            take_profit_pct: 4.0,
            max_open_positions: 3,
        }
    }
}

impl RiskLimits {
    /// Validates each limit and the relationships between them.
    pub fn validate(&self) -> ValidationReport {
        let mut v = Validator::new();
        v.check_percentage("max_position_pct", self.max_position_pct, false);
        v.check_percentage("max_daily_loss_pct", self.max_daily_loss_pct, false);
        v.check_percentage("stop_loss_pct", self.stop_loss_pct, false);
        v.check_percentage("take_profit_pct", self.take_profit_pct, false);
        v.check_range_u64(
            "max_open_positions",
            u64::from(self.max_open_positions),
            1,
            u64::from(MAX_OPEN_POSITIONS_LIMIT),
        );
        if self.max_daily_loss_pct.is_finite()
            && self.stop_loss_pct.is_finite()
            && self.max_daily_loss_pct < self.stop_loss_pct
        {
            v.warn(
                "max_daily_loss_pct",
                ErrorCode::CrossFieldConflict,
                "daily loss limit is tighter than one stop-loss; \
                 a single losing trade would halt trading for the day",
            );
        }
        if self.take_profit_pct.is_finite()
            && self.stop_loss_pct.is_finite()
            && self.take_profit_pct <= self.stop_loss_pct
        {
            v.warn(
                "take_profit_pct",
                ErrorCode::CrossFieldConflict,
                "take-profit is not larger than stop-loss; \
                 reward does not exceed risk per trade",
            );
        }
        v.finish()
    }
}

/// The full set of core config values validated together.
#[derive(Debug, Clone, PartialEq)]
pub struct TradingConfigValues {
    /// Trading symbol, e.g. `"BTCUSDT"`.
    pub symbol: String,
    /// Candle timeframe length in seconds.
    pub timeframe_secs: u64,
    /// How often to poll for new data, in milliseconds.
    pub poll_interval_ms: u64,
    /// Per-request timeout in milliseconds.
    pub request_timeout_ms: u64,
    /// Retry attempts for a failed request.
    pub max_retries: u32,
    /// Risk limits.
    pub risk: RiskLimits,
    /// API endpoint; must be the testnet endpoint.
    pub endpoint: String,
    /// Must be true in this build.
    pub testnet: bool,
    /// Must be false in this build.
    pub live_trading: bool,
    /// Paper-trading (simulated fills) toggle.
    pub paper_trading: bool,
    /// Optional free-text label for this config.
    pub label: String,
}

impl Default for TradingConfigValues {
    fn default() -> Self {
        Self {
            symbol: "BTCUSDT".to_string(),
            timeframe_secs: 900,
            poll_interval_ms: 5_000,
            request_timeout_ms: 10_000,
            max_retries: 3,
            risk: RiskLimits::default(),
            endpoint: format!("https://{TESTNET_HOST}"),
            testnet: true,
            live_trading: false,
            paper_trading: true,
            label: String::new(),
        }
    }
}

impl TradingConfigValues {
    /// Validates every field plus cross-field combinations, collecting
    /// all problems into one report.
    pub fn validate(&self) -> ValidationReport {
        let mut v = Validator::new();
        v.check_symbol("symbol", &self.symbol);
        v.report.record(validate_timeframe_secs(
            "timeframe_secs",
            self.timeframe_secs,
        ));
        v.check_range_u64(
            "poll_interval_ms",
            self.poll_interval_ms,
            MIN_POLL_INTERVAL_MS,
            MAX_POLL_INTERVAL_MS,
        );
        v.report.record(validate_timeout_ms(
            "request_timeout_ms",
            self.request_timeout_ms,
        ));
        v.check_range_u64(
            "max_retries",
            u64::from(self.max_retries),
            0,
            u64::from(MAX_RETRIES_LIMIT),
        );
        v.check_endpoint("endpoint", &self.endpoint);
        v.report.record(validate_live_trading_disabled(
            self.live_trading,
            self.testnet,
        ));
        v.report
            .record(validate_max_len("label", &self.label, MAX_TEXT_LEN));
        v.report
            .record(validate_no_embedded_secret("label", &self.label));
        v.report.merge(self.risk.validate());

        if self.request_timeout_ms <= self.poll_interval_ms {
            v.warn(
                "request_timeout_ms",
                ErrorCode::CrossFieldConflict,
                "request timeout is not longer than the poll interval; \
                 slow requests will overlap the next poll",
            );
        }
        let poll_exceeds_timeframe = self
            .timeframe_secs
            .checked_mul(1_000)
            .is_some_and(|timeframe_ms| self.poll_interval_ms > timeframe_ms);
        if poll_exceeds_timeframe {
            v.warn(
                "poll_interval_ms",
                ErrorCode::CrossFieldConflict,
                "poll interval is longer than one timeframe; \
                 candles may be missed",
            );
        }
        if !self.paper_trading && !self.testnet {
            v.report.add_error(FieldError::new(
                "paper_trading",
                ErrorCode::CrossFieldConflict,
                "paper trading is off while testnet is off; \
                 this build only supports paper/testnet operation",
            ));
        }
        v.finish()
    }

    /// True when [`TradingConfigValues::validate`] finds no errors.
    pub fn is_valid(&self) -> bool {
        self.validate().is_valid()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_config_is_valid() {
        let config = TradingConfigValues::default();
        let report = config.validate();
        assert!(report.is_valid(), "unexpected errors: {:?}", report.errors);
        assert!(config.is_valid());
    }

    #[test]
    fn range_and_percentage_rules() {
        assert!(validate_range_f64("x", 5.0, 0.0, 10.0).is_ok());
        assert!(validate_range_f64("x", 10.5, 0.0, 10.0).is_err());
        assert!(validate_range_f64("x", f64::NAN, 0.0, 10.0).is_err());
        assert!(validate_range_f64("x", 5.0, 10.0, 0.0).is_err());
        assert!(validate_range_u64("n", 3, 1, 5).is_ok());
        assert!(validate_range_i64("n", -3, -5, 5).is_ok());
        assert!(validate_percentage("p", 0.0, true).is_ok());
        assert!(validate_percentage("p", 0.0, false).is_err());
        assert!(validate_percentage("p", 100.1, true).is_err());
        assert!(validate_fraction("f", 0.5, false).is_ok());
        assert!(validate_fraction("f", 1.5, true).is_err());
        assert!(validate_positive_f64("p", 0.0).is_err());
        assert!(validate_non_negative_f64("p", 0.0).is_ok());
        assert!(validate_port("port", 443).is_ok());
        assert!(validate_port("port", 0).is_err());
        assert!(validate_port("port", 70_000).is_err());
        assert!(validate_timeout_ms("t", 5_000).is_ok());
        assert!(validate_timeout_ms("t", 1).is_err());
    }

    #[test]
    fn symbol_and_timeframe_rules() {
        assert!(is_valid_symbol("BTCUSDT"));
        assert!(is_valid_symbol("ETHUSDT"));
        assert!(!is_valid_symbol("btcusdt"));
        assert!(!is_valid_symbol("BTC"));
        assert!(!is_valid_symbol("BTC/USDT"));
        assert!(!is_valid_symbol("1TCUSDT"));
        assert!(!is_valid_symbol(""));
        assert!(validate_symbol("symbol", "BTCUSDT").is_ok());
        assert!(is_allowed_timeframe(900));
        assert!(!is_allowed_timeframe(123));
        assert!(validate_timeframe_secs("timeframe_secs", 60).is_ok());
        assert!(validate_timeframe_secs("timeframe_secs", 61).is_err());
    }

    #[test]
    fn endpoint_must_be_testnet_https() {
        assert!(validate_testnet_endpoint("endpoint", "https://testnet.binance.vision").is_ok());
        assert!(
            validate_testnet_endpoint("endpoint", "https://testnet.binance.vision/api").is_ok()
        );
        let live = validate_testnet_endpoint("endpoint", "https://api.binance.com");
        assert_eq!(
            live.map_err(|e| e.code),
            Err(ErrorCode::LiveTradingForbidden)
        );
        assert!(validate_testnet_endpoint("endpoint", "http://testnet.binance.vision").is_err());
        assert!(
            validate_testnet_endpoint("endpoint", "https://user:pass@testnet.binance.vision")
                .is_err()
        );
        assert!(validate_testnet_endpoint("endpoint", "https://example.com").is_err());
        assert!(validate_testnet_endpoint("endpoint", "").is_err());
        assert_eq!(
            extract_https_host("https://testnet.binance.vision:443/api"),
            Some("testnet.binance.vision")
        );
        assert_eq!(extract_https_host("not a url"), None);
        assert!(is_live_host("API.BINANCE.COM"));
        assert!(!is_live_host(TESTNET_HOST));
    }

    #[test]
    fn secrets_are_rejected() {
        assert!(is_secret_field_name("api_key"));
        assert!(is_secret_field_name("BINANCE_API_SECRET"));
        assert!(!is_secret_field_name("symbol"));
        assert!(validate_no_embedded_secret("api_key", "anything").is_err());
        assert!(validate_no_embedded_secret("api_key", "").is_ok());
        let key_like = "a1b2c3d4e5f6a7b8c9d0e1f2a3b4c5d6e7f8";
        assert!(looks_like_api_key(key_like));
        assert!(validate_no_embedded_secret("label", key_like).is_err());
        assert!(!looks_like_api_key("BTCUSDT"));
        assert!(validate_no_embedded_secret("label", "my test config").is_ok());
    }

    #[test]
    fn live_trading_flags_are_enforced() {
        assert!(validate_live_trading_disabled(false, true).is_ok());
        assert!(validate_live_trading_disabled(true, true).is_err());
        assert!(validate_live_trading_disabled(false, false).is_err());

        let config = TradingConfigValues {
            live_trading: true,
            endpoint: "https://api.binance.com".to_string(),
            ..TradingConfigValues::default()
        };
        let report = config.validate();
        assert!(!report.is_valid());
        assert!(report.error_count() >= 2);
        assert!(!report.errors_for_field("live_trading").is_empty());
    }

    #[test]
    fn report_collects_all_errors_and_warnings() {
        let mut config = TradingConfigValues {
            symbol: "bad symbol".to_string(),
            max_retries: MAX_RETRIES_LIMIT + 1,
            ..TradingConfigValues::default()
        };
        config.risk.max_position_pct = 150.0;
        config.risk.take_profit_pct = 1.0;
        config.risk.stop_loss_pct = 2.0;
        let report = config.validate();
        assert!(!report.is_valid());
        assert!(report.error_count() >= 3, "report: {}", report.summary());
        assert!(report.has_warnings());
        assert!(!report.is_empty());
        assert!(ValidationReport::new().is_empty());
    }

    #[test]
    fn validator_accumulates_checks() {
        let mut v = Validator::new();
        v.check_non_empty("name", "  ");
        v.check_percentage("pct", 50.0, false);
        v.check_symbol("symbol", "BTCUSDT");
        v.warn("pct", ErrorCode::CrossFieldConflict, "just a note");
        let report = v.finish();
        assert_eq!(report.error_count(), 1);
        assert_eq!(report.warning_count(), 1);
        assert_eq!(report.summary(), "1 error(s), 1 warning(s)");
        let shown = report.errors[0].to_string();
        assert!(shown.contains("name"));
        assert!(shown.contains("empty"));
    }
}
