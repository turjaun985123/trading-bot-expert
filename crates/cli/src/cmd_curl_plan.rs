//! Curl argv builder for Binance Spot testnet GET requests.
//!
//! This module is pure logic: it performs no network or file I/O and never
//! invokes a shell. It produces a program name plus a separate argument
//! vector, so a caller can pass the plan directly to a process API such as
//! `std::process::Command` without any shell interpretation.
//!
//! Security properties of every plan built here:
//!
//! * HTTPS only, and only for `testnet.binance.vision`.
//! * Only a small allowlist of read-only GET endpoints is accepted.
//! * No credentials, fragments, whitespace, control characters, or shell
//!   metacharacters are accepted in the URL.
//! * `--fail` makes HTTP error statuses fail instead of looking like data.
//! * Connect and total timeouts are always present and bounded.
//! * Redirects are disabled and the protocol is pinned to HTTPS.
//! * `--` precedes the URL, and the URL is always the final argument, so it
//!   can never be interpreted as a curl option.
//! * No API key or authorization header is ever added.

use std::fmt;

/// The curl executable name. Callers resolve it through their own `PATH`
/// handling; this module never builds a shell command line.
pub const CURL_PROGRAM: &str = "curl";

/// The only host this builder will ever target.
pub const TESTNET_HOST: &str = "testnet.binance.vision";

/// Base URL for Binance Spot testnet.
pub const TESTNET_BASE_URL: &str = "https://testnet.binance.vision";

/// Default TCP/TLS connect timeout, in seconds.
pub const DEFAULT_CONNECT_TIMEOUT_SECS: u32 = 5;

/// Default whole-request timeout, in seconds.
pub const DEFAULT_MAX_TIME_SECS: u32 = 15;

/// Smallest accepted connect timeout, in seconds.
pub const MIN_CONNECT_TIMEOUT_SECS: u32 = 1;

/// Largest accepted connect timeout, in seconds.
pub const MAX_CONNECT_TIMEOUT_SECS: u32 = 30;

/// Smallest accepted whole-request timeout, in seconds.
pub const MIN_MAX_TIME_SECS: u32 = 1;

/// Largest accepted whole-request timeout, in seconds.
pub const MAX_MAX_TIME_SECS: u32 = 120;

/// Maximum accepted URL length, in bytes.
pub const MAX_URL_LEN: usize = 2048;

/// Maximum accepted `User-Agent` length, in bytes.
pub const MAX_USER_AGENT_LEN: usize = 128;

/// Default `User-Agent` sent with testnet GET requests.
pub const DEFAULT_USER_AGENT: &str = "trading-bot-expert/0.1";

/// Read-only endpoints this builder accepts. Anything else is refused, so
/// order placement and account endpoints can never be reached through it.
pub const ALLOWED_ENDPOINTS: [&str; 4] = [
    "/api/v3/exchangeInfo",
    "/api/v3/klines",
    "/api/v3/ping",
    "/api/v3/time",
];

/// Query keys accepted on allowlisted endpoints.
pub const ALLOWED_QUERY_KEYS: [&str; 5] = ["endTime", "interval", "limit", "startTime", "symbol"];

/// Kline intervals accepted by the klines convenience builder.
pub const ALLOWED_INTERVALS: [&str; 9] = ["1m", "3m", "5m", "15m", "30m", "1h", "2h", "4h", "1d"];

/// Why a curl plan could not be built.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CurlPlanError {
    /// The URL was empty.
    EmptyUrl,
    /// The URL exceeded [`MAX_URL_LEN`] bytes.
    UrlTooLong {
        /// Actual URL length in bytes.
        len: usize,
        /// Maximum accepted length in bytes.
        max: usize,
    },
    /// The URL did not use the `https://` scheme.
    NotHttps,
    /// The URL host was not the testnet host.
    WrongHost,
    /// The URL authority carried credentials (`user:pass@host`).
    HasCredentials,
    /// The URL carried an explicit port other than 443.
    InvalidPort,
    /// The URL carried a `#fragment`.
    HasFragment,
    /// The URL contained whitespace, a control character, or a character
    /// that has no place in a plain testnet query URL.
    InvalidCharacter {
        /// The offending character.
        ch: char,
    },
    /// The URL path was not one of [`ALLOWED_ENDPOINTS`].
    EndpointNotAllowed,
    /// The query string was malformed or used a key outside
    /// [`ALLOWED_QUERY_KEYS`], or repeated a key.
    InvalidQuery,
    /// A required query key for the endpoint was missing.
    MissingQueryKey {
        /// The missing key name.
        key: &'static str,
    },
    /// A timeout was outside its accepted range.
    InvalidTimeout {
        /// Which timeout was rejected.
        field: &'static str,
        /// The rejected value, in seconds.
        value: u32,
        /// Smallest accepted value, in seconds.
        min: u32,
        /// Largest accepted value, in seconds.
        max: u32,
    },
    /// The whole-request timeout was shorter than the connect timeout.
    MaxTimeBelowConnectTimeout {
        /// Connect timeout, in seconds.
        connect_timeout_secs: u32,
        /// Whole-request timeout, in seconds.
        max_time_secs: u32,
    },
    /// The `User-Agent` value was empty, too long, or contained characters
    /// that could break header framing.
    InvalidUserAgent,
    /// A symbol passed to the klines builder was malformed.
    InvalidSymbol,
    /// An interval passed to the klines builder was not allowlisted.
    InvalidInterval,
    /// A kline limit passed to the klines builder was out of range.
    InvalidLimit {
        /// The rejected limit.
        limit: u32,
    },
}

impl fmt::Display for CurlPlanError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyUrl => write!(f, "url must not be empty"),
            Self::UrlTooLong { len, max } => {
                write!(f, "url is {len} bytes, maximum is {max}")
            }
            Self::NotHttps => write!(f, "url must use https"),
            Self::WrongHost => write!(f, "url host must be {TESTNET_HOST}"),
            Self::HasCredentials => write!(f, "url must not contain credentials"),
            Self::InvalidPort => write!(f, "url port must be 443 when present"),
            Self::HasFragment => write!(f, "url must not contain a fragment"),
            Self::InvalidCharacter { ch } => {
                write!(f, "url contains invalid character {ch:?}")
            }
            Self::EndpointNotAllowed => write!(f, "endpoint is not allowlisted for testnet GET"),
            Self::InvalidQuery => write!(f, "query string is malformed or not allowlisted"),
            Self::MissingQueryKey { key } => write!(f, "query is missing required key {key}"),
            Self::InvalidTimeout {
                field,
                value,
                min,
                max,
            } => write!(f, "{field} timeout {value}s is outside {min}..={max}s"),
            Self::MaxTimeBelowConnectTimeout {
                connect_timeout_secs,
                max_time_secs,
            } => write!(
                f,
                "max time {max_time_secs}s is below connect timeout {connect_timeout_secs}s"
            ),
            Self::InvalidUserAgent => write!(f, "user agent is empty, too long, or unsafe"),
            Self::InvalidSymbol => write!(f, "symbol must be 5-12 uppercase alphanumerics"),
            Self::InvalidInterval => write!(f, "interval is not allowlisted"),
            Self::InvalidLimit { limit } => {
                write!(f, "limit {limit} is outside 1..=1000")
            }
        }
    }
}

impl std::error::Error for CurlPlanError {}

/// Options controlling timeouts and the `User-Agent` header.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CurlGetOptions {
    /// TCP/TLS connect timeout, in seconds.
    pub connect_timeout_secs: u32,
    /// Whole-request timeout, in seconds.
    pub max_time_secs: u32,
    /// Value for the `User-Agent` header.
    pub user_agent: String,
}

impl Default for CurlGetOptions {
    fn default() -> Self {
        Self {
            connect_timeout_secs: DEFAULT_CONNECT_TIMEOUT_SECS,
            max_time_secs: DEFAULT_MAX_TIME_SECS,
            user_agent: DEFAULT_USER_AGENT.to_owned(),
        }
    }
}

impl CurlGetOptions {
    /// Options with the default bounded timeouts and user agent.
    pub fn new() -> Self {
        Self::default()
    }

    /// Return a copy with the given timeouts, in seconds.
    pub fn with_timeouts(mut self, connect_timeout_secs: u32, max_time_secs: u32) -> Self {
        self.connect_timeout_secs = connect_timeout_secs;
        self.max_time_secs = max_time_secs;
        self
    }

    /// Return a copy with the given `User-Agent` value.
    pub fn with_user_agent(mut self, user_agent: &str) -> Self {
        self.user_agent = user_agent.to_owned();
        self
    }

    /// Check that timeouts are bounded and the user agent is header-safe.
    pub fn validate(&self) -> Result<(), CurlPlanError> {
        if !(MIN_CONNECT_TIMEOUT_SECS..=MAX_CONNECT_TIMEOUT_SECS)
            .contains(&self.connect_timeout_secs)
        {
            return Err(CurlPlanError::InvalidTimeout {
                field: "connect",
                value: self.connect_timeout_secs,
                min: MIN_CONNECT_TIMEOUT_SECS,
                max: MAX_CONNECT_TIMEOUT_SECS,
            });
        }
        if !(MIN_MAX_TIME_SECS..=MAX_MAX_TIME_SECS).contains(&self.max_time_secs) {
            return Err(CurlPlanError::InvalidTimeout {
                field: "max-time",
                value: self.max_time_secs,
                min: MIN_MAX_TIME_SECS,
                max: MAX_MAX_TIME_SECS,
            });
        }
        if self.max_time_secs < self.connect_timeout_secs {
            return Err(CurlPlanError::MaxTimeBelowConnectTimeout {
                connect_timeout_secs: self.connect_timeout_secs,
                max_time_secs: self.max_time_secs,
            });
        }
        validate_user_agent(&self.user_agent)
    }
}

/// A ready-to-execute curl invocation: a program plus separate arguments.
///
/// There is deliberately no shell string form for execution. [`Self::describe`]
/// exists only so logs and dry-run output can show the plan to a human.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CurlPlan {
    /// Program name, always [`CURL_PROGRAM`] for plans built here.
    pub program: String,
    /// Arguments in order; the final argument is always the URL.
    pub args: Vec<String>,
}

impl CurlPlan {
    /// Full argv, program first, suitable for a process API that takes an
    /// argument vector.
    pub fn argv(&self) -> Vec<String> {
        let mut argv = Vec::with_capacity(self.args.len().saturating_add(1));
        argv.push(self.program.clone());
        argv.extend(self.args.iter().cloned());
        argv
    }

    /// The URL this plan fetches: always the final argument.
    pub fn url(&self) -> Option<&str> {
        self.args.last().map(String::as_str)
    }

    /// Number of arguments, excluding the program name.
    pub fn len(&self) -> usize {
        self.args.len()
    }

    /// Whether the plan has no arguments. Plans built here are never empty.
    pub fn is_empty(&self) -> bool {
        self.args.is_empty()
    }

    /// Whether `flag` appears as a whole argument in the plan.
    pub fn contains_flag(&self, flag: &str) -> bool {
        self.args.iter().any(|arg| arg == flag)
    }

    /// Human-readable rendering for logs and dry runs only.
    ///
    /// Arguments containing characters outside a conservative safe set are
    /// single-quoted. This text must never be handed to a shell; execution
    /// uses [`Self::argv`] instead.
    pub fn describe(&self) -> String {
        let mut out = quote_for_display(&self.program);
        for arg in &self.args {
            out.push(' ');
            out.push_str(&quote_for_display(arg));
        }
        out
    }
}

impl fmt::Display for CurlPlan {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.describe())
    }
}

/// Validate a candidate testnet GET URL without building a plan.
///
/// Accepts only `https://testnet.binance.vision` (optionally with explicit
/// port 443), an allowlisted endpoint path, and a plain allowlisted query.
pub fn validate_testnet_url(url: &str) -> Result<(), CurlPlanError> {
    if url.is_empty() {
        return Err(CurlPlanError::EmptyUrl);
    }
    if url.len() > MAX_URL_LEN {
        return Err(CurlPlanError::UrlTooLong {
            len: url.len(),
            max: MAX_URL_LEN,
        });
    }
    if url.contains('#') {
        return Err(CurlPlanError::HasFragment);
    }
    for ch in url.chars() {
        if !is_url_char(ch) {
            return Err(CurlPlanError::InvalidCharacter { ch });
        }
    }
    let rest = url
        .strip_prefix("https://")
        .ok_or(CurlPlanError::NotHttps)?;
    let (authority, tail) = match rest.find('/') {
        Some(idx) => (&rest[..idx], &rest[idx..]),
        None => (rest, ""),
    };
    if authority.contains('@') {
        return Err(CurlPlanError::HasCredentials);
    }
    validate_authority(authority)?;
    let (path, query) = match tail.split_once('?') {
        Some((path, query)) => (path, Some(query)),
        None => (tail, None),
    };
    if !ALLOWED_ENDPOINTS.contains(&path) {
        return Err(CurlPlanError::EndpointNotAllowed);
    }
    validate_query(path, query)
}

/// Build a curl plan for one testnet GET request.
///
/// The argument order is fixed: failure and silence flags first, protocol
/// pinning and timeouts next, the GET method and headers after that, then
/// `--`, and finally the URL as the last argument.
pub fn build_curl_get_plan(url: &str, options: &CurlGetOptions) -> Result<CurlPlan, CurlPlanError> {
    options.validate()?;
    validate_testnet_url(url)?;
    let args = vec![
        "--fail".to_owned(),
        "--silent".to_owned(),
        "--show-error".to_owned(),
        "--proto".to_owned(),
        "=https".to_owned(),
        "--proto-redir".to_owned(),
        "=https".to_owned(),
        "--max-redirs".to_owned(),
        "0".to_owned(),
        "--tlsv1.2".to_owned(),
        "--connect-timeout".to_owned(),
        options.connect_timeout_secs.to_string(),
        "--max-time".to_owned(),
        options.max_time_secs.to_string(),
        "--retry".to_owned(),
        "0".to_owned(),
        "--request".to_owned(),
        "GET".to_owned(),
        "--header".to_owned(),
        "Accept: application/json".to_owned(),
        "--user-agent".to_owned(),
        options.user_agent.clone(),
        "--output".to_owned(),
        "-".to_owned(),
        "--".to_owned(),
        url.to_owned(),
    ];
    Ok(CurlPlan {
        program: CURL_PROGRAM.to_owned(),
        args,
    })
}

/// Build a curl plan with default timeouts and user agent.
pub fn build_default_curl_get_plan(url: &str) -> Result<CurlPlan, CurlPlanError> {
    build_curl_get_plan(url, &CurlGetOptions::default())
}

/// Build a curl plan for a testnet klines GET.
///
/// `symbol` must be 5-12 uppercase alphanumeric characters, `interval` must
/// be allowlisted, and `limit` must be within `1..=1000`. The constructed
/// URL is revalidated by [`build_curl_get_plan`] before the plan is returned.
pub fn build_klines_curl_plan(
    symbol: &str,
    interval: &str,
    limit: u32,
    options: &CurlGetOptions,
) -> Result<CurlPlan, CurlPlanError> {
    if !is_valid_symbol(symbol) {
        return Err(CurlPlanError::InvalidSymbol);
    }
    if !ALLOWED_INTERVALS.contains(&interval) {
        return Err(CurlPlanError::InvalidInterval);
    }
    if !(1..=1000).contains(&limit) {
        return Err(CurlPlanError::InvalidLimit { limit });
    }
    let url = format!(
        "{TESTNET_BASE_URL}/api/v3/klines?symbol={symbol}&interval={interval}&limit={limit}"
    );
    build_curl_get_plan(&url, options)
}

/// Build a curl plan for the Step 3 gate request: BTCUSDT, 15m klines.
pub fn build_btcusdt_15m_klines_curl_plan(
    limit: u32,
    options: &CurlGetOptions,
) -> Result<CurlPlan, CurlPlanError> {
    build_klines_curl_plan("BTCUSDT", "15m", limit, options)
}

/// Whether `symbol` is shaped like an uppercase spot symbol, e.g. `BTCUSDT`.
pub fn is_valid_symbol(symbol: &str) -> bool {
    (5..=12).contains(&symbol.len())
        && symbol
            .chars()
            .all(|ch| ch.is_ascii_uppercase() || ch.is_ascii_digit())
}

fn validate_authority(authority: &str) -> Result<(), CurlPlanError> {
    if authority == TESTNET_HOST {
        return Ok(());
    }
    if let Some(port) = authority
        .strip_prefix(TESTNET_HOST)
        .and_then(|r| r.strip_prefix(':'))
    {
        if port == "443" {
            return Ok(());
        }
        return Err(CurlPlanError::InvalidPort);
    }
    Err(CurlPlanError::WrongHost)
}

fn validate_query(path: &str, query: Option<&str>) -> Result<(), CurlPlanError> {
    let mut seen: Vec<&str> = Vec::new();
    if let Some(query) = query {
        if query.is_empty() || query.contains('?') {
            return Err(CurlPlanError::InvalidQuery);
        }
        for pair in query.split('&') {
            let (key, value) = pair.split_once('=').ok_or(CurlPlanError::InvalidQuery)?;
            if !ALLOWED_QUERY_KEYS.contains(&key) || seen.contains(&key) {
                return Err(CurlPlanError::InvalidQuery);
            }
            if value.is_empty() || !value.chars().all(is_query_value_char) {
                return Err(CurlPlanError::InvalidQuery);
            }
            seen.push(key);
        }
    }
    if path == "/api/v3/klines" {
        for required in ["symbol", "interval"] {
            if !seen.contains(&required) {
                return Err(CurlPlanError::MissingQueryKey { key: required });
            }
        }
    }
    if (path == "/api/v3/ping" || path == "/api/v3/time") && !seen.is_empty() {
        return Err(CurlPlanError::InvalidQuery);
    }
    Ok(())
}

fn validate_user_agent(user_agent: &str) -> Result<(), CurlPlanError> {
    if user_agent.is_empty() || user_agent.len() > MAX_USER_AGENT_LEN {
        return Err(CurlPlanError::InvalidUserAgent);
    }
    if user_agent.starts_with('-') {
        return Err(CurlPlanError::InvalidUserAgent);
    }
    let safe = user_agent
        .chars()
        .all(|ch| ch.is_ascii_graphic() || ch == ' ');
    if safe {
        Ok(())
    } else {
        Err(CurlPlanError::InvalidUserAgent)
    }
}

fn is_url_char(ch: char) -> bool {
    ch.is_ascii_alphanumeric()
        || matches!(
            ch,
            '-' | '.' | '_' | '~' | '/' | ':' | '?' | '&' | '=' | '+'
        )
}

fn is_query_value_char(ch: char) -> bool {
    ch.is_ascii_alphanumeric() || matches!(ch, '-' | '.' | '_')
}

fn is_display_safe_char(ch: char) -> bool {
    ch.is_ascii_alphanumeric() || matches!(ch, '-' | '.' | '_' | '/' | ':' | '=')
}

fn quote_for_display(arg: &str) -> String {
    let safe = !arg.is_empty() && arg.chars().all(is_display_safe_char);
    if safe {
        return arg.to_owned();
    }
    let mut out = String::with_capacity(arg.len().saturating_add(2));
    out.push('\'');
    for ch in arg.chars() {
        if ch == '\'' {
            out.push_str("'\\''");
        } else {
            out.push(ch);
        }
    }
    out.push('\'');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const KLINES_URL: &str =
        "https://testnet.binance.vision/api/v3/klines?symbol=BTCUSDT&interval=15m&limit=100";

    #[test]
    fn plan_has_fail_timeouts_and_url_last() {
        let plan = build_default_curl_get_plan(KLINES_URL).expect("valid testnet url");
        assert_eq!(plan.program, "curl");
        assert_eq!(plan.url(), Some(KLINES_URL));
        let separator = plan.args.len() - 2;
        assert_eq!(plan.args[separator], "--");
        assert!(plan.contains_flag("--fail"));
        assert!(plan.contains_flag("--silent"));
        assert!(plan.contains_flag("--show-error"));
        assert!(plan.contains_flag("--connect-timeout"));
        assert!(plan.contains_flag("--max-time"));
        assert!(plan.contains_flag("GET"));
        assert!(!plan.is_empty());
        assert_eq!(plan.len(), plan.args.len());
    }

    #[test]
    fn argv_starts_with_program_and_never_uses_a_shell() {
        let plan = build_default_curl_get_plan(KLINES_URL).expect("valid testnet url");
        let argv = plan.argv();
        assert_eq!(argv.first().map(String::as_str), Some("curl"));
        assert_eq!(argv.last().map(String::as_str), Some(KLINES_URL));
        assert!(!argv
            .iter()
            .any(|arg| arg == "-c" || arg == "sh" || arg == "bash"));
    }

    #[test]
    fn rejects_non_https_wrong_host_and_credentials() {
        let http = "http://testnet.binance.vision/api/v3/ping";
        assert_eq!(validate_testnet_url(http), Err(CurlPlanError::NotHttps));
        let other = "https://example.com/api/v3/ping";
        assert_eq!(validate_testnet_url(other), Err(CurlPlanError::WrongHost));
        let creds = "https://user:pass@testnet.binance.vision/api/v3/ping";
        assert_eq!(
            validate_testnet_url(creds),
            Err(CurlPlanError::HasCredentials)
        );
        let port = "https://testnet.binance.vision:8443/api/v3/ping";
        assert_eq!(validate_testnet_url(port), Err(CurlPlanError::InvalidPort));
        let ok_port = "https://testnet.binance.vision:443/api/v3/ping";
        assert_eq!(validate_testnet_url(ok_port), Ok(()));
    }

    #[test]
    fn rejects_fragments_metacharacters_and_bad_endpoints() {
        let fragment = "https://testnet.binance.vision/api/v3/ping#x";
        assert_eq!(
            validate_testnet_url(fragment),
            Err(CurlPlanError::HasFragment)
        );
        let shell = "https://testnet.binance.vision/api/v3/ping;rm";
        assert!(matches!(
            validate_testnet_url(shell),
            Err(CurlPlanError::InvalidCharacter { ch: ';' })
        ));
        let spaced = "https://testnet.binance.vision/api/v3/ping ";
        assert!(matches!(
            validate_testnet_url(spaced),
            Err(CurlPlanError::InvalidCharacter { ch: ' ' })
        ));
        let order = "https://testnet.binance.vision/api/v3/order";
        assert_eq!(
            validate_testnet_url(order),
            Err(CurlPlanError::EndpointNotAllowed)
        );
        assert_eq!(validate_testnet_url(""), Err(CurlPlanError::EmptyUrl));
    }

    #[test]
    fn rejects_bad_query_and_missing_klines_keys() {
        let unknown =
            "https://testnet.binance.vision/api/v3/klines?symbol=BTCUSDT&interval=15m&x=1";
        assert_eq!(
            validate_testnet_url(unknown),
            Err(CurlPlanError::InvalidQuery)
        );
        let dup =
            "https://testnet.binance.vision/api/v3/exchangeInfo?symbol=BTCUSDT&symbol=ETHUSDT";
        assert_eq!(validate_testnet_url(dup), Err(CurlPlanError::InvalidQuery));
        let missing = "https://testnet.binance.vision/api/v3/klines?symbol=BTCUSDT";
        assert_eq!(
            validate_testnet_url(missing),
            Err(CurlPlanError::MissingQueryKey { key: "interval" })
        );
        let ping_query = "https://testnet.binance.vision/api/v3/ping?limit=1";
        assert_eq!(
            validate_testnet_url(ping_query),
            Err(CurlPlanError::InvalidQuery)
        );
    }

    #[test]
    fn rejects_unbounded_timeouts_and_unsafe_user_agent() {
        let zero = CurlGetOptions::new().with_timeouts(0, 15);
        assert!(matches!(
            build_curl_get_plan(KLINES_URL, &zero),
            Err(CurlPlanError::InvalidTimeout {
                field: "connect",
                ..
            })
        ));
        let huge = CurlGetOptions::new().with_timeouts(5, 10_000);
        assert!(matches!(
            build_curl_get_plan(KLINES_URL, &huge),
            Err(CurlPlanError::InvalidTimeout {
                field: "max-time",
                ..
            })
        ));
        let inverted = CurlGetOptions::new().with_timeouts(20, 10);
        assert!(matches!(
            build_curl_get_plan(KLINES_URL, &inverted),
            Err(CurlPlanError::MaxTimeBelowConnectTimeout { .. })
        ));
        let injected = CurlGetOptions::new().with_user_agent("agent\r\nX-Evil: 1");
        assert_eq!(
            build_curl_get_plan(KLINES_URL, &injected),
            Err(CurlPlanError::InvalidUserAgent)
        );
    }

    #[test]
    fn klines_builder_builds_gate_request_and_validates_inputs() {
        let plan =
            build_btcusdt_15m_klines_curl_plan(100, &CurlGetOptions::new()).expect("gate request");
        assert_eq!(plan.url(), Some(KLINES_URL));
        let bad_symbol = build_klines_curl_plan("btc", "15m", 100, &CurlGetOptions::new());
        assert_eq!(bad_symbol, Err(CurlPlanError::InvalidSymbol));
        let bad_interval = build_klines_curl_plan("BTCUSDT", "7m", 100, &CurlGetOptions::new());
        assert_eq!(bad_interval, Err(CurlPlanError::InvalidInterval));
        let bad_limit = build_klines_curl_plan("BTCUSDT", "15m", 0, &CurlGetOptions::new());
        assert_eq!(bad_limit, Err(CurlPlanError::InvalidLimit { limit: 0 }));
        assert!(is_valid_symbol("BTCUSDT"));
        assert!(!is_valid_symbol("BTC USDT"));
    }

    #[test]
    fn custom_timeouts_appear_in_argv_and_display_quotes_url() {
        let options = CurlGetOptions::new().with_timeouts(3, 9);
        let plan = build_curl_get_plan(KLINES_URL, &options).expect("valid options");
        let connect = plan
            .args
            .iter()
            .position(|arg| arg == "--connect-timeout")
            .expect("connect flag");
        assert_eq!(plan.args[connect + 1], "3");
        let max_time = plan
            .args
            .iter()
            .position(|arg| arg == "--max-time")
            .expect("max-time flag");
        assert_eq!(plan.args[max_time + 1], "9");
        let shown = plan.describe();
        assert!(shown.starts_with("curl --fail"));
        assert!(shown.ends_with(&format!("-- '{KLINES_URL}'")));
        assert_eq!(format!("{plan}"), shown);
    }
}
