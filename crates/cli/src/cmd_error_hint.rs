//! User-facing error hints for the CLI's known failure modes.
//!
//! Step 3 fetches BTCUSDT 15m klines from Binance Spot testnet only
//! (`testnet.binance.vision`), with no API keys and no orders. The failures
//! a user can actually hit in that flow are few and specific, so each one
//! gets a plain-language explanation and concrete next actions instead of a
//! bare error string:
//!
//! * HTTP 451 — the testnet endpoint refused the request for legal /
//!   geographic reasons (observed from the build VM; CI therefore uses a
//!   synthetic, testnet-shaped fixture and never depends on live network).
//! * Network failure — DNS, connection, TLS, or timeout problems.
//! * Bad fixture — the offline fixture file is missing, malformed, or does
//!   not match the expected testnet kline shape.
//! * Missing `curl` — the external fetcher the CLI shells out to is not
//!   installed or not on `PATH`.
//!
//! This module is pure logic: it classifies error messages, HTTP status
//! codes, and `curl` exit codes, and formats hints. It performs no network
//! or file I/O, holds no credentials, and never suggests switching to a
//! live endpoint or adding API keys as a workaround.

/// Classification of a CLI failure that has a prepared hint.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ErrorKind {
    /// HTTP 451 (Unavailable For Legal Reasons) from the testnet endpoint.
    Http451,
    /// Any other HTTP error status returned by the testnet endpoint.
    HttpStatus(u16),
    /// DNS, connection, TLS, or timeout failure before any HTTP response.
    NetworkFailure,
    /// The offline fixture is missing, malformed, or the wrong shape.
    BadFixture,
    /// The `curl` executable could not be found or started.
    MissingCurl,
    /// Anything not recognised; the hint asks for the raw message.
    #[default]
    Unknown,
}

impl ErrorKind {
    /// Short stable label, suitable for logs and status lines.
    pub fn label(self) -> &'static str {
        match self {
            ErrorKind::Http451 => "http-451",
            ErrorKind::HttpStatus(_) => "http-status",
            ErrorKind::NetworkFailure => "network-failure",
            ErrorKind::BadFixture => "bad-fixture",
            ErrorKind::MissingCurl => "missing-curl",
            ErrorKind::Unknown => "unknown",
        }
    }

    /// Whether simply retrying the same command might succeed.
    ///
    /// Network failures and server-side (5xx) statuses are transient.
    /// HTTP 451, a bad fixture, and a missing `curl` will fail identically
    /// on every retry until the user changes something.
    pub fn is_retryable(self) -> bool {
        match self {
            ErrorKind::NetworkFailure => true,
            ErrorKind::HttpStatus(code) => (500..=599).contains(&code),
            ErrorKind::Http451
            | ErrorKind::BadFixture
            | ErrorKind::MissingCurl
            | ErrorKind::Unknown => false,
        }
    }

    /// Suggested process exit code for this failure.
    ///
    /// Codes are distinct per kind so scripts can tell the failure modes
    /// apart without parsing the message. Zero is never returned.
    pub fn exit_code(self) -> u8 {
        match self {
            ErrorKind::Http451 => 21,
            ErrorKind::HttpStatus(_) => 22,
            ErrorKind::NetworkFailure => 23,
            ErrorKind::BadFixture => 24,
            ErrorKind::MissingCurl => 25,
            ErrorKind::Unknown => 1,
        }
    }
}

/// A prepared, user-facing hint for one [`ErrorKind`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ErrorHint {
    /// The failure this hint describes.
    pub kind: ErrorKind,
    /// One-line headline.
    pub title: &'static str,
    /// What happened, in plain language.
    pub explanation: &'static str,
    /// Concrete next actions, in the order to try them.
    pub actions: &'static [&'static str],
    /// Whether retrying unchanged might succeed (mirrors the kind).
    pub retryable: bool,
    /// Suggested process exit code (mirrors the kind).
    pub exit_code: u8,
}

impl ErrorHint {
    /// Number of suggested actions in this hint.
    pub fn action_count(&self) -> usize {
        self.actions.len()
    }

    /// Whether this hint carries no suggested actions.
    pub fn is_empty(&self) -> bool {
        self.actions.is_empty()
    }
}

/// Returns the prepared hint for `kind`.
pub fn hint_for_kind(kind: ErrorKind) -> ErrorHint {
    let (title, explanation, actions): (&str, &str, &[&str]) = match kind {
        ErrorKind::Http451 => (
            "Testnet endpoint refused the request (HTTP 451)",
            "HTTP 451 means the server will not serve this request for legal \
             or geographic reasons. This is a property of where the request \
             comes from, not of your command, and retrying from the same \
             network will keep failing. It is not fixed by API keys, and \
             this tool never falls back to a live endpoint.",
            &[
                "Work offline with the bundled synthetic fixture instead of \
                 fetching: it is testnet-shaped and labelled as synthetic.",
                "If you have a network where testnet.binance.vision is \
                 reachable, run the fetch from there and bring the file back.",
                "Do not switch to a live Binance endpoint to get around \
                 this; Step 3 is testnet-only by design.",
            ],
        ),
        ErrorKind::HttpStatus(_) => (
            "Testnet endpoint returned an HTTP error",
            "The testnet server answered, but with an error status instead \
             of kline data. A 5xx status is usually a transient server \
             problem; a 4xx status usually means the request itself (for \
             example the symbol or interval) was rejected.",
            &[
                "Check the symbol and interval: Step 3 supports BTCUSDT \
                 with the 15m timeframe.",
                "For a 5xx status, wait a short while and retry once.",
                "For a 4xx status, fix the request rather than retrying; \
                 no API key is needed or accepted for public testnet klines.",
                "If it persists, fall back to the offline synthetic fixture.",
            ],
        ),
        ErrorKind::NetworkFailure => (
            "Could not reach the testnet endpoint",
            "The request never got an HTTP response: name resolution, the \
             connection, TLS, or a timeout failed first. This is a local \
             network problem, not a rejection by the server.",
            &[
                "Check your internet connection and DNS, then retry.",
                "Check whether a proxy or firewall is blocking outbound \
                 HTTPS to testnet.binance.vision.",
                "If you are offline, use the bundled synthetic fixture; \
                 backtests and replay need no network.",
            ],
        ),
        ErrorKind::BadFixture => (
            "Fixture file is missing or malformed",
            "The offline fixture could not be read as testnet-shaped \
             BTCUSDT 15m klines. The file may be missing, truncated, not \
             valid JSON, or shaped differently from the expected array of \
             kline rows. Fixture data is synthetic and labelled as such; \
             a bad fixture says nothing about the real market.",
            &[
                "Check the fixture path exists and points at the file you \
                 meant to use.",
                "Re-create or re-download the fixture; do not hand-edit \
                 rows into a different shape.",
                "Confirm each row is a kline array with open time, OHLC, \
                 and volume fields in testnet order.",
            ],
        ),
        ErrorKind::MissingCurl => (
            "curl is not installed or not on PATH",
            "Fetching shells out to the external curl program, and it \
             could not be started. Nothing was sent over the network, and \
             no other part of the tool is affected.",
            &[
                "Install curl with your system package manager, then retry.",
                "If curl is installed, check that its directory is on PATH \
                 for the shell running this tool.",
                "Offline commands (fixture replay and backtest) work \
                 without curl.",
            ],
        ),
        ErrorKind::Unknown => (
            "Unexpected error",
            "This failure does not match a known Step 3 failure mode, so \
             there is no specific guidance for it yet.",
            &[
                "Re-run with the raw error message visible and keep it \
                 verbatim when reporting the problem.",
                "Note the command, symbol, and timeframe you used.",
                "Try the offline synthetic fixture to separate fetch \
                 problems from replay or backtest problems.",
            ],
        ),
    };
    ErrorHint {
        kind,
        title,
        explanation,
        actions,
        retryable: kind.is_retryable(),
        exit_code: kind.exit_code(),
    }
}

/// Returns the hint for an HTTP status code from the testnet endpoint.
///
/// Status 451 gets its dedicated hint; other error statuses map to
/// [`ErrorKind::HttpStatus`]. A success status (below 400) is not an
/// error, so it maps to [`ErrorKind::Unknown`] rather than inventing a
/// failure the caller did not have.
pub fn hint_for_status(status: u16) -> ErrorHint {
    hint_for_kind(kind_for_status(status))
}

/// Maps an HTTP status code to its [`ErrorKind`].
pub fn kind_for_status(status: u16) -> ErrorKind {
    match status {
        451 => ErrorKind::Http451,
        400..=599 => ErrorKind::HttpStatus(status),
        _ => ErrorKind::Unknown,
    }
}

/// Maps a `curl` process exit code to its [`ErrorKind`].
///
/// The codes handled are the ones this CLI can plausibly surface:
/// 6 (could not resolve host), 7 (failed to connect), 28 (timeout), and
/// 35 / 60 (TLS handshake / certificate problems) are network failures;
/// 22 is curl's "HTTP page not retrieved" under `--fail`, reported as a
/// generic HTTP status because the exact code is not in the exit code;
/// 127 is the conventional shell code for a missing command. Exit code 0
/// is success, not an error, and maps to [`ErrorKind::Unknown`].
pub fn kind_for_curl_exit(code: i32) -> ErrorKind {
    match code {
        6 | 7 | 28 | 35 | 60 => ErrorKind::NetworkFailure,
        22 => ErrorKind::HttpStatus(0),
        127 => ErrorKind::MissingCurl,
        _ => ErrorKind::Unknown,
    }
}

/// Classifies a raw error message into an [`ErrorKind`].
///
/// Matching is case-insensitive and substring-based, tuned to the messages
/// `curl`, the shell, and this CLI's fixture loader actually produce.
/// Precedence is deliberate: a missing `curl` is reported before any
/// network wording in the same message, HTTP 451 before generic HTTP or
/// fixture wording, and fixture problems before network wording, because
/// those are the causes the user must act on first. Empty or unrecognised
/// input yields [`ErrorKind::Unknown`]; this never panics.
pub fn classify_message(message: &str) -> ErrorKind {
    let text = message.to_ascii_lowercase();
    if text.trim().is_empty() {
        return ErrorKind::Unknown;
    }
    if is_missing_curl(&text) {
        return ErrorKind::MissingCurl;
    }
    if contains_status_code(&text, "451") {
        return ErrorKind::Http451;
    }
    if is_bad_fixture(&text) {
        return ErrorKind::BadFixture;
    }
    if is_network_failure(&text) {
        return ErrorKind::NetworkFailure;
    }
    if let Some(status) = extract_http_status(&text) {
        return kind_for_status(status);
    }
    ErrorKind::Unknown
}

/// Returns the hint for a raw error message, via [`classify_message`].
pub fn hint_for_message(message: &str) -> ErrorHint {
    hint_for_kind(classify_message(message))
}

/// Formats a hint as a multi-line block for stderr.
///
/// The first line carries the headline (with the status code for
/// [`ErrorKind::HttpStatus`] when one is known), followed by the
/// explanation and a numbered list of actions.
pub fn format_hint(hint: &ErrorHint) -> String {
    let mut out = String::new();
    match hint.kind {
        ErrorKind::HttpStatus(code) if code != 0 => {
            out.push_str(&format!("error: {} ({code})\n", hint.title));
        }
        _ => {
            out.push_str(&format!("error: {}\n", hint.title));
        }
    }
    out.push_str(&format!("{}\n", hint.explanation));
    if !hint.actions.is_empty() {
        out.push_str("next steps:\n");
        for (index, action) in hint.actions.iter().enumerate() {
            let step = index.saturating_add(1);
            out.push_str(&format!("  {step}. {action}\n"));
        }
    }
    if hint.retryable {
        out.push_str("retrying unchanged may succeed.\n");
    }
    out
}

/// Formats the hint for a raw error message, via [`classify_message`].
pub fn format_hint_for_message(message: &str) -> String {
    format_hint(&hint_for_message(message))
}

/// One-line summary of a hint, for status lines and logs.
pub fn summary_line(hint: &ErrorHint) -> String {
    format!(
        "{}: {} (exit {}, retryable: {})",
        hint.kind.label(),
        hint.title,
        hint.exit_code,
        hint.retryable,
    )
}

/// Whether lower-cased `text` says the `curl` program itself is missing.
pub fn is_missing_curl(text: &str) -> bool {
    let mentions_curl = text.contains("curl");
    if !mentions_curl {
        return false;
    }
    text.contains("command not found")
        || text.contains("not found")
        || text.contains("no such file")
        || text.contains("not recognized")
        || text.contains("cannot find")
        || text.contains("failed to spawn")
        || text.contains("failed to execute")
        || text.contains("os error 2")
}

/// Whether lower-cased `text` describes a fixture loading problem.
pub fn is_bad_fixture(text: &str) -> bool {
    if text.contains("fixture") {
        return true;
    }
    // Fixture-shaped JSON failures that may not name the fixture.
    text.contains("invalid json")
        || text.contains("unexpected end of json")
        || text.contains("expected kline")
        || text.contains("malformed kline")
}

/// Whether lower-cased `text` describes a network-layer failure.
pub fn is_network_failure(text: &str) -> bool {
    const NEEDLES: &[&str] = &[
        "could not resolve",
        "name resolution",
        "failed to connect",
        "connection refused",
        "connection reset",
        "connection timed out",
        "timed out",
        "timeout",
        "network is unreachable",
        "no route to host",
        "ssl",
        "tls",
        "certificate",
        "curl: (6)",
        "curl: (7)",
        "curl: (28)",
        "curl: (35)",
        "curl: (60)",
    ];
    NEEDLES.iter().any(|needle| text.contains(needle))
}

/// Whether `text` contains `code` as a standalone number, not as part of
/// a longer digit run (so `4510` does not count as HTTP 451).
pub fn contains_status_code(text: &str, code: &str) -> bool {
    if code.is_empty() || text.len() < code.len() {
        return false;
    }
    let bytes = text.as_bytes();
    let mut start = 0usize;
    while let Some(offset) = text[start..].find(code) {
        let begin = start.saturating_add(offset);
        let end = begin.saturating_add(code.len());
        let before_ok = begin == 0 || !bytes[begin - 1].is_ascii_digit();
        let after_ok = end >= bytes.len() || !bytes[end].is_ascii_digit();
        if before_ok && after_ok {
            return true;
        }
        start = begin.saturating_add(1);
        if start >= text.len() {
            break;
        }
    }
    false
}

/// Extracts the first plausible HTTP error status (400-599) from
/// lower-cased `text`, but only when the text frames it as an HTTP or
/// status code, so unrelated numbers are not misread as statuses.
pub fn extract_http_status(text: &str) -> Option<u16> {
    if !text.contains("http") && !text.contains("status") && !text.contains("code") {
        return None;
    }
    let bytes = text.as_bytes();
    let mut index = 0usize;
    while index < bytes.len() {
        if bytes[index].is_ascii_digit() {
            let begin = index;
            while index < bytes.len() && bytes[index].is_ascii_digit() {
                index = index.saturating_add(1);
            }
            let parsed = if index.saturating_sub(begin) == 3 {
                text[begin..index].parse::<u16>().ok()
            } else {
                None
            };
            if let Some(value) = parsed.filter(|value| (400..=599).contains(value)) {
                return Some(value);
            }
        } else {
            index = index.saturating_add(1);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn http_451_gets_dedicated_non_retryable_hint() {
        let hint = hint_for_status(451);
        assert_eq!(hint.kind, ErrorKind::Http451);
        assert!(!hint.retryable);
        assert_eq!(hint.exit_code, 21);
        assert!(hint.explanation.contains("legal"));
        assert!(hint.actions.iter().any(|a| a.contains("fixture")));
        // The hint must never steer the user to a live endpoint or keys.
        assert!(hint
            .actions
            .iter()
            .any(|a| a.contains("Do not switch to a live")));
    }

    #[test]
    fn other_statuses_map_and_retry_only_for_5xx() {
        assert_eq!(kind_for_status(400), ErrorKind::HttpStatus(400));
        assert!(!kind_for_status(400).is_retryable());
        assert!(kind_for_status(503).is_retryable());
        assert_eq!(kind_for_status(200), ErrorKind::Unknown);
        assert_eq!(kind_for_status(0), ErrorKind::Unknown);
        let formatted = format_hint(&hint_for_status(503));
        assert!(formatted.contains("(503)"));
        assert!(formatted.contains("retrying unchanged may succeed."));
    }

    #[test]
    fn classifies_each_known_message_shape() {
        assert_eq!(
            classify_message("curl: (22) The requested URL returned error: 451"),
            ErrorKind::Http451,
        );
        assert_eq!(
            classify_message("curl: (6) Could not resolve host: testnet.binance.vision"),
            ErrorKind::NetworkFailure,
        );
        assert_eq!(
            classify_message("connection timed out after 10s"),
            ErrorKind::NetworkFailure
        );
        assert_eq!(
            classify_message("failed to load fixture: invalid json at line 3"),
            ErrorKind::BadFixture,
        );
        assert_eq!(
            classify_message("bash: curl: command not found"),
            ErrorKind::MissingCurl
        );
        assert_eq!(
            classify_message("'curl' is not recognized as a command"),
            ErrorKind::MissingCurl,
        );
        assert_eq!(
            classify_message("HTTP status 429 from testnet"),
            ErrorKind::HttpStatus(429)
        );
    }

    #[test]
    fn classification_precedence_and_robustness() {
        // Missing curl wins over network wording in the same message.
        assert_eq!(
            classify_message("curl: command not found; could not resolve host"),
            ErrorKind::MissingCurl,
        );
        // 451 as part of a longer number is not HTTP 451.
        assert_eq!(classify_message("read 4510 rows"), ErrorKind::Unknown);
        assert!(contains_status_code("error: 451.", "451"));
        assert!(!contains_status_code("error: 1451", "451"));
        assert!(!contains_status_code("", "451"));
        assert!(!contains_status_code("451", ""));
        // Empty and garbage input never panic and stay Unknown.
        assert_eq!(classify_message(""), ErrorKind::Unknown);
        assert_eq!(classify_message("   \n\t"), ErrorKind::Unknown);
        assert_eq!(classify_message("???"), ErrorKind::Unknown);
        assert_eq!(extract_http_status("took 503 ms"), None);
        assert_eq!(extract_http_status("status: 503"), Some(503));
    }

    #[test]
    fn curl_exit_codes_map_to_kinds() {
        assert_eq!(kind_for_curl_exit(6), ErrorKind::NetworkFailure);
        assert_eq!(kind_for_curl_exit(7), ErrorKind::NetworkFailure);
        assert_eq!(kind_for_curl_exit(28), ErrorKind::NetworkFailure);
        assert_eq!(kind_for_curl_exit(60), ErrorKind::NetworkFailure);
        assert_eq!(kind_for_curl_exit(22), ErrorKind::HttpStatus(0));
        assert_eq!(kind_for_curl_exit(127), ErrorKind::MissingCurl);
        assert_eq!(kind_for_curl_exit(0), ErrorKind::Unknown);
        assert_eq!(kind_for_curl_exit(-1), ErrorKind::Unknown);
    }

    #[test]
    fn every_hint_is_complete_and_formats() {
        let kinds = [
            ErrorKind::Http451,
            ErrorKind::HttpStatus(500),
            ErrorKind::NetworkFailure,
            ErrorKind::BadFixture,
            ErrorKind::MissingCurl,
            ErrorKind::Unknown,
        ];
        for kind in kinds {
            let hint = hint_for_kind(kind);
            assert_eq!(hint.kind, kind);
            assert!(!hint.title.is_empty());
            assert!(!hint.explanation.is_empty());
            assert!(!hint.is_empty());
            assert_eq!(hint.action_count(), hint.actions.len());
            assert_ne!(hint.exit_code, 0);
            let formatted = format_hint(&hint);
            assert!(formatted.starts_with("error: "));
            assert!(formatted.contains("next steps:"));
            assert!(formatted.contains("  1. "));
            let summary = summary_line(&hint);
            assert!(summary.starts_with(kind.label()));
        }
        // Exit codes are distinct per kind.
        let mut codes: Vec<u8> = kinds.iter().map(|k| k.exit_code()).collect();
        codes.sort_unstable();
        codes.dedup();
        assert_eq!(codes.len(), kinds.len());
    }

    #[test]
    fn message_hint_end_to_end() {
        let formatted = format_hint_for_message("curl: (7) Failed to connect to host");
        assert!(formatted.contains("Could not reach the testnet endpoint"));
        assert!(formatted.contains("synthetic fixture"));
        let fixture = hint_for_message("fixture file is malformed");
        assert_eq!(fixture.kind, ErrorKind::BadFixture);
        assert!(!fixture.retryable);
    }
}
