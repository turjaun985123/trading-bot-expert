//! Binance Spot API error-code classification.
//!
//! This module is a pure, dependency-free lookup layer for the numeric
//! error codes returned by the Binance Spot API (testnet included). It
//! performs no network calls, holds no credentials, and makes no trading
//! decisions: it only maps a raw `i32` code to a stable category, a
//! human-readable name/description, and conservative retry advice so
//! callers can decide whether to back off, fix the request, refresh the
//! timestamp, or check order state before doing anything else.
//!
//! Unknown or future codes are handled gracefully: they classify as
//! [`BnErrorCategory::Unknown`] (or by documented numeric range where
//! that is safe) instead of panicking.

use std::fmt;

/// Coarse category for a Binance API error code.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BnErrorCategory {
    /// Code is not recognised and its range gives no safe hint.
    Unknown,
    /// Exchange-side failure (for example `-1000`, `-1006`).
    Server,
    /// Service is shutting down or temporarily unavailable (`-1016`).
    ServiceUnavailable,
    /// Disconnected, timed out, or response status is unknown.
    /// The request may or may not have been executed.
    NetworkTimeout,
    /// Too many requests / orders; the caller must slow down.
    RateLimit,
    /// Missing, malformed, or rejected API key / authorisation.
    Auth,
    /// Request timestamp outside the allowed receive window (`-1021`).
    Timestamp,
    /// Invalid request signature (`-1022`).
    Signature,
    /// Malformed request: illegal chars, missing/extra/bad parameters.
    RequestValidation,
    /// Bad or unknown trading symbol (`-1121`).
    Symbol,
    /// Order failed a symbol filter such as price/lot-size (`-1013`).
    FilterFailure,
    /// New order or cancel was rejected by the matching engine.
    OrderRejected,
    /// Referenced order does not exist or is archived.
    OrderNotFound,
    /// Account state prevents the operation (for example no trading
    /// window or withdrawal not allowed).
    AccountRestriction,
}

/// Conservative advice on whether/how a failed request may be retried.
///
/// This is advice only. In particular, order placement must never be
/// blindly retried after a timeout: check order status first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BnRetryAdvice {
    /// Do not retry without changing something first.
    DoNotRetry,
    /// Retry only after exponential backoff (rate limits, 5xx).
    RetryAfterBackoff,
    /// Fix the request parameters, then a fresh request may be sent.
    FixRequestFirst,
    /// Re-sync local time / widen `recvWindow`, then retry once.
    RefreshTimestamp,
    /// Credentials are the problem; retrying unchanged will fail.
    FixCredentialsFirst,
    /// Outcome is unknown: query order/account state before retrying.
    CheckStateFirst,
}

/// Severity hint for logging/alerting, independent of retry advice.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum BnErrorSeverity {
    /// Caller bug or expected rejection; log at debug/info.
    Low,
    /// Transient or configuration problem; log at warn.
    Medium,
    /// Exchange outage, auth failure, or unknown order outcome.
    High,
}

/// A Binance API error code, wrapping the raw signed integer.
///
/// Binance codes are negative (for example `-2010`). Zero and positive
/// values are accepted as input so parsing never panics, but they
/// classify as [`BnErrorCategory::Unknown`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct BnErrorCode {
    code: i32,
}

impl BnErrorCode {
    /// Wraps a raw Binance error code.
    pub const fn new(code: i32) -> Self {
        Self { code }
    }

    /// Returns the raw numeric code.
    pub const fn code(self) -> i32 {
        self.code
    }

    /// Parses a code from a decimal string such as `"-2010"`.
    ///
    /// Surrounding whitespace is ignored. Empty, non-numeric, or
    /// out-of-`i32`-range input returns `None` instead of panicking.
    pub fn parse(text: &str) -> Option<Self> {
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return None;
        }
        trimmed.parse::<i32>().ok().map(Self::new)
    }

    /// Extracts a code from a Binance JSON error body, for example
    /// `{"code":-2010,"msg":"Account has insufficient balance."}`.
    ///
    /// This is a deliberately small scanner, not a JSON parser: it
    /// finds the first `"code"` key and reads the following integer.
    /// Returns `None` for empty input or when no integer follows.
    pub fn extract_from_json(body: &str) -> Option<Self> {
        let key = "\"code\"";
        let start = body.find(key)? + key.len();
        let rest = body.get(start..)?;
        let colon = rest.find(':')?;
        let after = rest.get(colon + 1..)?.trim_start();
        let mut end = 0usize;
        for (index, ch) in after.char_indices() {
            let is_sign = index == 0 && (ch == '-' || ch == '+');
            if ch.is_ascii_digit() || is_sign {
                end = index + ch.len_utf8();
            } else {
                break;
            }
        }
        if end == 0 {
            return None;
        }
        Self::parse(after.get(..end)?)
    }

    /// Returns `true` when this exact code is in the known table.
    pub const fn is_known(self) -> bool {
        known_name(self.code).is_some()
    }

    /// Stable machine-readable name, or `"UNKNOWN_CODE"` if unlisted.
    pub const fn name(self) -> &'static str {
        match known_name(self.code) {
            Some(name) => name,
            None => "UNKNOWN_CODE",
        }
    }

    /// Short human-readable description of the code.
    pub const fn description(self) -> &'static str {
        known_description(self.code)
    }

    /// Coarse category used for handling decisions.
    pub const fn category(self) -> BnErrorCategory {
        classify(self.code)
    }

    /// Conservative retry advice for this code.
    pub const fn retry_advice(self) -> BnRetryAdvice {
        match self.category() {
            BnErrorCategory::RateLimit
            | BnErrorCategory::Server
            | BnErrorCategory::ServiceUnavailable => BnRetryAdvice::RetryAfterBackoff,
            BnErrorCategory::NetworkTimeout => BnRetryAdvice::CheckStateFirst,
            BnErrorCategory::Timestamp => BnRetryAdvice::RefreshTimestamp,
            BnErrorCategory::Auth | BnErrorCategory::Signature => {
                BnRetryAdvice::FixCredentialsFirst
            }
            BnErrorCategory::RequestValidation
            | BnErrorCategory::Symbol
            | BnErrorCategory::FilterFailure => BnRetryAdvice::FixRequestFirst,
            BnErrorCategory::Unknown
            | BnErrorCategory::OrderRejected
            | BnErrorCategory::OrderNotFound
            | BnErrorCategory::AccountRestriction => BnRetryAdvice::DoNotRetry,
        }
    }

    /// `true` only when retrying the *same* request after a backoff is
    /// the documented-safe response (rate limit / server / shutdown).
    ///
    /// Timeouts deliberately return `false`: the original request may
    /// have executed, so state must be checked first.
    pub const fn is_retryable_after_backoff(self) -> bool {
        matches!(self.retry_advice(), BnRetryAdvice::RetryAfterBackoff)
    }

    /// `true` when the outcome of the original request is unknown and
    /// order/account state must be queried before any retry.
    pub const fn outcome_unknown(self) -> bool {
        matches!(self.code, -1001 | -1006 | -1007)
    }

    /// `true` for rate-limit codes (`-1003`, `-1015`).
    pub const fn is_rate_limit(self) -> bool {
        matches!(self.category(), BnErrorCategory::RateLimit)
    }

    /// `true` for authentication / signature failures.
    pub const fn is_auth_error(self) -> bool {
        matches!(
            self.category(),
            BnErrorCategory::Auth | BnErrorCategory::Signature
        )
    }

    /// `true` for order-level rejections and missing orders.
    pub const fn is_order_error(self) -> bool {
        matches!(
            self.category(),
            BnErrorCategory::OrderRejected
                | BnErrorCategory::OrderNotFound
                | BnErrorCategory::FilterFailure
        )
    }

    /// Severity hint for logging and alerting.
    pub const fn severity(self) -> BnErrorSeverity {
        match self.category() {
            BnErrorCategory::Server
            | BnErrorCategory::ServiceUnavailable
            | BnErrorCategory::Auth
            | BnErrorCategory::Signature => BnErrorSeverity::High,
            BnErrorCategory::NetworkTimeout
            | BnErrorCategory::RateLimit
            | BnErrorCategory::Timestamp
            | BnErrorCategory::Unknown => BnErrorSeverity::Medium,
            BnErrorCategory::RequestValidation
            | BnErrorCategory::Symbol
            | BnErrorCategory::FilterFailure
            | BnErrorCategory::OrderRejected
            | BnErrorCategory::OrderNotFound
            | BnErrorCategory::AccountRestriction => BnErrorSeverity::Low,
        }
    }
}

impl fmt::Display for BnErrorCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} ({})", self.code, self.name())
    }
}

impl From<i32> for BnErrorCode {
    fn from(code: i32) -> Self {
        Self::new(code)
    }
}

/// Classifies a raw Binance error code into a [`BnErrorCategory`].
///
/// Exact known codes win first. Unlisted codes fall back to the
/// documented Binance ranges (`-1xxx` general/request, `-2xxx`
/// order/account) only where the range itself is a safe hint;
/// anything else, including zero and positive values, is `Unknown`.
pub const fn classify(code: i32) -> BnErrorCategory {
    match code {
        -1001 | -1006 | -1007 => BnErrorCategory::NetworkTimeout,
        -1003 | -1015 => BnErrorCategory::RateLimit,
        -1002 | -2014 | -2015 => BnErrorCategory::Auth,
        -1016 => BnErrorCategory::ServiceUnavailable,
        -1021 => BnErrorCategory::Timestamp,
        -1022 => BnErrorCategory::Signature,
        -1013 => BnErrorCategory::FilterFailure,
        -1121 => BnErrorCategory::Symbol,
        -2010 | -2011 | -2039 => BnErrorCategory::OrderRejected,
        -2013 | -2026 => BnErrorCategory::OrderNotFound,
        -1113 | -2016 => BnErrorCategory::AccountRestriction,
        -1000 | -1010 | -1020 => BnErrorCategory::Server,
        // Documented request-issue block: malformed parameters etc.
        -1199..=-1100 => BnErrorCategory::RequestValidation,
        // Remaining general block (-1000s) is exchange-side.
        -1099..=-1001 => BnErrorCategory::Server,
        // Remaining order/account block: treat as an order rejection
        // rather than retryable, which is the safe default.
        -2999..=-2000 => BnErrorCategory::OrderRejected,
        _ => BnErrorCategory::Unknown,
    }
}

/// Classifies an HTTP status when no Binance error body is available.
///
/// `418`/`429` are Binance rate-limit/IP-ban responses, `401`/`403`
/// are auth/WAF rejections, and `5xx` means the execution status of
/// the request is unknown, so callers must check state first.
pub const fn classify_http_status(status: u16) -> BnErrorCategory {
    match status {
        401 | 403 => BnErrorCategory::Auth,
        418 | 429 => BnErrorCategory::RateLimit,
        500..=599 => BnErrorCategory::NetworkTimeout,
        400..=499 => BnErrorCategory::RequestValidation,
        _ => BnErrorCategory::Unknown,
    }
}

/// Returns the documented name for a known code, if listed.
const fn known_name(code: i32) -> Option<&'static str> {
    let name = match code {
        -1000 => "UNKNOWN",
        -1001 => "DISCONNECTED",
        -1002 => "UNAUTHORIZED",
        -1003 => "TOO_MANY_REQUESTS",
        -1006 => "UNEXPECTED_RESP",
        -1007 => "TIMEOUT",
        -1010 => "ERROR_MSG_RECEIVED",
        -1013 => "FILTER_FAILURE",
        -1014 => "INVALID_ORDER_COMPOSITION",
        -1015 => "TOO_MANY_ORDERS",
        -1016 => "SERVICE_SHUTTING_DOWN",
        -1020 => "UNSUPPORTED_OPERATION",
        -1021 => "INVALID_TIMESTAMP",
        -1022 => "INVALID_SIGNATURE",
        -1100 => "ILLEGAL_CHARS",
        -1101 => "TOO_MANY_PARAMETERS",
        -1102 => "MANDATORY_PARAM_EMPTY_OR_MALFORMED",
        -1103 => "UNKNOWN_PARAM",
        -1104 => "UNREAD_PARAMETERS",
        -1105 => "PARAM_EMPTY",
        -1106 => "PARAM_NOT_REQUIRED",
        -1108 => "BAD_ASSET",
        -1110 => "BAD_INSTRUMENT_TYPE",
        -1111 => "BAD_PRECISION",
        -1112 => "NO_DEPTH",
        -1113 => "WITHDRAWAL_NOT_ALLOWED",
        -1114 => "TIF_NOT_REQUIRED",
        -1115 => "INVALID_TIF",
        -1116 => "INVALID_ORDER_TYPE",
        -1117 => "INVALID_SIDE",
        -1118 => "EMPTY_NEW_CL_ORD_ID",
        -1119 => "EMPTY_ORG_CL_ORD_ID",
        -1120 => "BAD_INTERVAL",
        -1121 => "BAD_SYMBOL",
        -1125 => "INVALID_LISTEN_KEY",
        -1127 => "MORE_THAN_XX_HOURS",
        -1128 => "OPTIONAL_PARAMS_BAD_COMBO",
        -1130 => "INVALID_PARAMETER",
        -1135 => "INVALID_JSON",
        -1139 => "INVALID_ORDER_ID",
        -1141 => "DUP_CL_ORD_ID",
        -2010 => "NEW_ORDER_REJECTED",
        -2011 => "CANCEL_REJECTED",
        -2013 => "NO_SUCH_ORDER",
        -2014 => "BAD_API_KEY_FMT",
        -2015 => "REJECTED_MBX_KEY",
        -2016 => "NO_TRADING_WINDOW",
        -2026 => "ORDER_ARCHIVED",
        -2039 => "ORDER_CANCEL_REPLACE_FAILED",
        _ => return None,
    };
    Some(name)
}

/// Returns a short description for a known code.
const fn known_description(code: i32) -> &'static str {
    match code {
        -1000 => "Unknown error; execution status is not guaranteed.",
        -1001 => "Disconnected; execution status is unknown.",
        -1002 => "Not authorised to execute this request.",
        -1003 => "Too many requests; slow down to avoid an IP ban.",
        -1006 => "Unexpected response; execution status is unknown.",
        -1007 => "Timeout waiting for a response; status is unknown.",
        -1013 => "Order failed a symbol filter (price, lot size, etc.).",
        -1015 => "Too many open orders for this account/symbol.",
        -1016 => "Service is shutting down; retry after a backoff.",
        -1021 => "Timestamp outside the receive window; sync local time.",
        -1022 => "Signature for this request is not valid.",
        -1102 => "A mandatory parameter was empty or malformed.",
        -1121 => "Invalid or unknown trading symbol.",
        -2010 => "New order was rejected by the matching engine.",
        -2011 => "Cancel request was rejected.",
        -2013 => "Order does not exist.",
        -2014 => "API key format is invalid.",
        -2015 => "API key, IP, or permissions rejected this request.",
        -2016 => "No trading window is currently open for this symbol.",
        -2026 => "Order is archived and no longer queryable here.",
        _ => {
            if known_name(code).is_some() {
                "Known Binance error; see name."
            } else {
                "Unrecognised Binance error code."
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_codes_classify_and_advise() {
        let rate = BnErrorCode::new(-1003);
        assert_eq!(rate.name(), "TOO_MANY_REQUESTS");
        assert_eq!(rate.category(), BnErrorCategory::RateLimit);
        assert!(rate.is_rate_limit());
        assert!(rate.is_retryable_after_backoff());
        assert_eq!(rate.retry_advice(), BnRetryAdvice::RetryAfterBackoff);

        let ts = BnErrorCode::new(-1021);
        assert_eq!(ts.category(), BnErrorCategory::Timestamp);
        assert_eq!(ts.retry_advice(), BnRetryAdvice::RefreshTimestamp);
        assert!(!ts.is_retryable_after_backoff());

        let rejected = BnErrorCode::new(-2010);
        assert_eq!(rejected.category(), BnErrorCategory::OrderRejected);
        assert!(rejected.is_order_error());
        assert_eq!(rejected.retry_advice(), BnRetryAdvice::DoNotRetry);
        assert_eq!(rejected.severity(), BnErrorSeverity::Low);
    }

    #[test]
    fn timeouts_require_state_check_not_blind_retry() {
        for code in [-1001, -1006, -1007] {
            let err = BnErrorCode::new(code);
            assert_eq!(err.category(), BnErrorCategory::NetworkTimeout);
            assert!(err.outcome_unknown());
            assert!(!err.is_retryable_after_backoff());
            assert_eq!(err.retry_advice(), BnRetryAdvice::CheckStateFirst);
        }
        assert_eq!(classify_http_status(503), BnErrorCategory::NetworkTimeout);
        assert_eq!(classify_http_status(429), BnErrorCategory::RateLimit);
        assert_eq!(classify_http_status(418), BnErrorCategory::RateLimit);
        assert_eq!(classify_http_status(200), BnErrorCategory::Unknown);
    }

    #[test]
    fn unknown_and_edge_codes_never_panic() {
        for code in [0, 1, 42, -1, -999, -9999, i32::MIN, i32::MAX] {
            let err = BnErrorCode::new(code);
            assert_eq!(err.category(), BnErrorCategory::Unknown);
            assert_eq!(err.name(), "UNKNOWN_CODE");
            assert!(!err.is_known());
            assert!(!err.is_retryable_after_backoff());
        }
        // Unlisted codes inside documented ranges get a safe hint.
        assert_eq!(classify(-1150), BnErrorCategory::RequestValidation);
        assert_eq!(classify(-2050), BnErrorCategory::OrderRejected);
        assert_eq!(classify(-1050), BnErrorCategory::Server);
    }

    #[test]
    fn parsing_handles_valid_and_malformed_input() {
        assert_eq!(BnErrorCode::parse(" -2010 "), Some(BnErrorCode::new(-2010)));
        assert_eq!(BnErrorCode::parse(""), None);
        assert_eq!(BnErrorCode::parse("   "), None);
        assert_eq!(BnErrorCode::parse("abc"), None);
        assert_eq!(BnErrorCode::parse("99999999999999999999"), None);

        let body = "{\"code\":-2015,\"msg\":\"Invalid API-key.\"}";
        let extracted = BnErrorCode::extract_from_json(body);
        assert_eq!(extracted, Some(BnErrorCode::new(-2015)));
        assert!(extracted.expect("code present").is_auth_error());
        assert_eq!(BnErrorCode::extract_from_json(""), None);
        assert_eq!(BnErrorCode::extract_from_json("{}"), None);
        assert_eq!(BnErrorCode::extract_from_json("{\"code\":\"x\"}"), None);
        assert_eq!(
            BnErrorCode::extract_from_json("{\"code\": -1121}"),
            Some(BnErrorCode::new(-1121))
        );
    }

    #[test]
    fn display_and_conversion_are_stable() {
        let err = BnErrorCode::from(-1121);
        assert_eq!(err.code(), -1121);
        assert_eq!(err.to_string(), "-1121 (BAD_SYMBOL)");
        assert_eq!(err.category(), BnErrorCategory::Symbol);
        assert_eq!(err.retry_advice(), BnRetryAdvice::FixRequestFirst);
    }
}
