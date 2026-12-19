//! Parsing and classification of Binance Spot error response bodies.
//!
//! Binance reports most request failures as a small JSON object shaped like
//! `{"code":-1121,"msg":"Invalid symbol."}`. This module parses that shape
//! with no external crates and classifies the failure so callers can decide
//! whether a retry could plausibly succeed or whether the request itself
//! must be fixed first.
//!
//! Classification policy:
//! - Rate-limit failures are retryable, but only after a longer backoff.
//! - Transient server, disconnect, timeout, and shutdown failures are
//!   retryable with ordinary exponential backoff.
//! - Invalid parameters, invalid symbols or intervals, authentication
//!   failures, and rejected operations are fatal for the request as sent:
//!   retrying the identical request will fail the same way.
//! - Unknown codes are fatal unless the HTTP status itself is a recognised
//!   transient status (for example 502, 503, or 504), so an unrecognised
//!   failure is never retried blindly.
//!
//! This is pure logic only: no network, file, or environment access, and no
//! credentials are involved. It is intended for the testnet data path, where
//! public market-data requests need no API key at all.

use std::fmt;

/// Whether a failed request may be retried as-is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BnErrorClass {
    /// Transient failure; retrying after backoff may succeed.
    Retryable,
    /// Rate limited; retryable only after a substantially longer backoff.
    RateLimited,
    /// The request as sent will keep failing; fix it instead of retrying.
    Fatal,
}

impl BnErrorClass {
    /// Stable lowercase name for logs and metrics labels.
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Retryable => "retryable",
            Self::RateLimited => "rate_limited",
            Self::Fatal => "fatal",
        }
    }

    /// True when a retry of the identical request could succeed.
    pub fn is_retryable(&self) -> bool {
        matches!(self, Self::Retryable | Self::RateLimited)
    }

    /// True when the identical request must not be retried.
    pub fn is_fatal(&self) -> bool {
        matches!(self, Self::Fatal)
    }
}

impl fmt::Display for BnErrorClass {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Finer-grained reason behind a [`BnErrorClass`], for logging and metrics.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BnErrorCategory {
    /// Too many requests or orders in the current window.
    RateLimit,
    /// Server-side transient failure, disconnect, or shutdown.
    TransientServer,
    /// The request timed out waiting for a response.
    Timeout,
    /// Clock skew: the request timestamp fell outside the receive window.
    TimestampSkew,
    /// Malformed, missing, unknown, or out-of-range request parameters.
    InvalidRequest,
    /// Missing, malformed, or rejected credentials or signature.
    Auth,
    /// Unknown symbol, interval, or similar market identifier.
    InvalidMarket,
    /// The operation was understood but rejected by the matching engine.
    Rejected,
    /// Unrecognised code and no informative HTTP status.
    Unknown,
}

impl BnErrorCategory {
    /// Stable lowercase name for logs and metrics labels.
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::RateLimit => "rate_limit",
            Self::TransientServer => "transient_server",
            Self::Timeout => "timeout",
            Self::TimestampSkew => "timestamp_skew",
            Self::InvalidRequest => "invalid_request",
            Self::Auth => "auth",
            Self::InvalidMarket => "invalid_market",
            Self::Rejected => "rejected",
            Self::Unknown => "unknown",
        }
    }

    /// The retry class implied by this category alone.
    pub fn class(&self) -> BnErrorClass {
        match self {
            Self::RateLimit => BnErrorClass::RateLimited,
            Self::TransientServer | Self::Timeout | Self::TimestampSkew => BnErrorClass::Retryable,
            Self::InvalidRequest
            | Self::Auth
            | Self::InvalidMarket
            | Self::Rejected
            | Self::Unknown => BnErrorClass::Fatal,
        }
    }
}

impl fmt::Display for BnErrorCategory {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A parsed Binance error body: `{"code": <int>, "msg": <string>}`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct BnErrorBody {
    /// Binance numeric error code, negative for the documented failures.
    pub code: i64,
    /// Human-readable message; empty when the body carried no `msg` field.
    pub msg: String,
}

impl BnErrorBody {
    /// Category implied by this body's error code.
    pub fn category(&self) -> BnErrorCategory {
        category_for_code(self.code)
    }

    /// Retry class implied by this body's error code alone.
    pub fn class(&self) -> BnErrorClass {
        self.category().class()
    }

    /// True when retrying the identical request could succeed.
    pub fn is_retryable(&self) -> bool {
        self.class().is_retryable()
    }

    /// True when the identical request must not be retried.
    pub fn is_fatal(&self) -> bool {
        self.class().is_fatal()
    }

    /// One-line summary suitable for a log line.
    pub fn summary(&self) -> String {
        let code = self.code;
        let msg = &self.msg;
        if msg.is_empty() {
            format!("Binance error {code}")
        } else {
            format!("Binance error {code}: {msg}")
        }
    }
}

impl fmt::Display for BnErrorBody {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.summary())
    }
}

/// Why a response body could not be read as a Binance error object.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BnErrorParseError {
    /// The body was empty or only whitespace.
    Empty,
    /// The body did not start with a JSON object (for example an HTML page).
    NotObject,
    /// The JSON object had no `code` field.
    MissingCode,
    /// The `code` field was present but not an integer.
    InvalidCode,
    /// A string field was malformed or unterminated.
    InvalidString,
    /// The JSON structure was malformed or nested implausibly deeply.
    Malformed,
    /// Non-whitespace data followed the closing brace of the object.
    TrailingData,
}

impl BnErrorParseError {
    /// Stable lowercase name for logs and metrics labels.
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Empty => "empty",
            Self::NotObject => "not_object",
            Self::MissingCode => "missing_code",
            Self::InvalidCode => "invalid_code",
            Self::InvalidString => "invalid_string",
            Self::Malformed => "malformed",
            Self::TrailingData => "trailing_data",
        }
    }
}

impl fmt::Display for BnErrorParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let name = self.as_str();
        write!(f, "unparseable Binance error body: {name}")
    }
}

impl std::error::Error for BnErrorParseError {}

/// An HTTP failure combined with whatever error body could be parsed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BnHttpError {
    /// HTTP status code, when the caller has one.
    pub http_status: Option<u16>,
    /// Parsed error body, when the body was a Binance error object.
    pub body: Option<BnErrorBody>,
    /// Why the body did not parse, when it did not.
    pub parse_error: Option<BnErrorParseError>,
    /// Final category after combining status and body.
    pub category: BnErrorCategory,
    /// Final retry class after combining status and body.
    pub class: BnErrorClass,
}

impl BnHttpError {
    /// True when retrying the identical request could succeed.
    pub fn is_retryable(&self) -> bool {
        self.class.is_retryable()
    }

    /// True when the identical request must not be retried.
    pub fn is_fatal(&self) -> bool {
        self.class.is_fatal()
    }

    /// Suggested delay before retry attempt `attempt` (0-based), if any.
    pub fn retry_delay_ms(&self, attempt: u32) -> Option<u64> {
        suggested_retry_delay_ms(self.class, attempt)
    }

    /// One-line summary suitable for a log line.
    pub fn summary(&self) -> String {
        let class = self.class.as_str();
        match (&self.http_status, &self.body) {
            (Some(status), Some(body)) => {
                let detail = body.summary();
                format!("HTTP {status} ({class}): {detail}")
            }
            (Some(status), None) => format!("HTTP {status} ({class})"),
            (None, Some(body)) => {
                let detail = body.summary();
                format!("{detail} ({class})")
            }
            (None, None) => format!("unknown Binance failure ({class})"),
        }
    }
}

impl fmt::Display for BnHttpError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.summary())
    }
}

/// Category for a documented Binance error code.
///
/// Codes follow the public Binance Spot error-code table. Anything not in
/// the table is [`BnErrorCategory::Unknown`], which is fatal unless an HTTP
/// status says otherwise; see [`classify_http_error`].
pub fn category_for_code(code: i64) -> BnErrorCategory {
    match code {
        // Too many requests / too many orders in the window.
        -1003 | -1015 => BnErrorCategory::RateLimit,
        // Unknown server error, disconnect, unexpected response, and
        // service shutting down: all transient from the client's side.
        -1000 | -1001 | -1006 | -1016 => BnErrorCategory::TransientServer,
        // Timeout waiting for the server to respond.
        -1007 => BnErrorCategory::Timeout,
        // Timestamp outside the receive window: retry after clock resync.
        -1021 => BnErrorCategory::TimestampSkew,
        // Unauthorized, bad signature, malformed or rejected key.
        -1002 | -1022 | -2014 | -2015 => BnErrorCategory::Auth,
        // Bad interval or bad symbol.
        -1120 | -1121 => BnErrorCategory::InvalidMarket,
        // Order or cancel rejected, no such order, no trading window.
        -2010 | -2011 | -2013 | -2016 => BnErrorCategory::Rejected,
        // Invalid message, unsupported operation, and the -11xx parameter
        // family: illegal chars, wrong/missing/extra params, precision,
        // no depth, bad time-in-force/order-type/side, empty client ids,
        // invalid listen key, lookback and parameter-combination errors.
        -1013
        | -1020
        | -1106..=-1100
        | -1111
        | -1112
        | -1119..=-1114
        | -1125
        | -1127
        | -1128
        | -1130 => BnErrorCategory::InvalidRequest,
        _ => BnErrorCategory::Unknown,
    }
}

/// Retry class for a Binance error code alone.
pub fn class_for_code(code: i64) -> BnErrorClass {
    category_for_code(code).class()
}

/// True when this error code alone marks the failure as retryable.
pub fn is_retryable_code(code: i64) -> bool {
    class_for_code(code).is_retryable()
}

/// True when this error code alone marks the failure as fatal.
pub fn is_fatal_code(code: i64) -> bool {
    class_for_code(code).is_fatal()
}

/// Category implied by an HTTP status alone, ignoring any error body.
///
/// 418 is Binance's "IP auto-banned for repeated rate-limit violations"
/// status and 429 is the ordinary rate-limit status; both are rate limits.
/// 408 and the gateway/server statuses are transient. Client-error
/// statuses are invalid requests, and 401/403 are auth failures.
pub fn category_for_http_status(status: u16) -> BnErrorCategory {
    match status {
        418 | 429 => BnErrorCategory::RateLimit,
        408 => BnErrorCategory::Timeout,
        500 | 502 | 503 | 504 => BnErrorCategory::TransientServer,
        401 | 403 => BnErrorCategory::Auth,
        400..=499 => BnErrorCategory::InvalidRequest,
        _ => BnErrorCategory::Unknown,
    }
}

/// Retry class for an HTTP status alone.
pub fn class_for_http_status(status: u16) -> BnErrorClass {
    category_for_http_status(status).class()
}

/// Combine an HTTP status and a raw response body into one verdict.
///
/// Precedence, most specific signal first:
/// 1. HTTP 418/429 always means rate limited, whatever the body says.
/// 2. A recognised Binance error code decides next, so for example a 400
///    carrying `-1121` is an invalid-market fatal, not a generic 400.
/// 3. Otherwise the HTTP status decides, which covers HTML error pages
///    from a gateway (502/503 with no JSON body) as transient.
/// 4. With neither signal the failure is unknown and fatal.
pub fn classify_http_error(http_status: Option<u16>, body: &str) -> BnHttpError {
    let (parsed_body, parse_error) = match parse_bn_error_body(body) {
        Ok(parsed) => (Some(parsed), None),
        Err(error) => (None, Some(error)),
    };
    let status_category = http_status.map(category_for_http_status);
    let body_category = parsed_body.as_ref().map(BnErrorBody::category);
    let category = if status_category == Some(BnErrorCategory::RateLimit) {
        BnErrorCategory::RateLimit
    } else if let Some(known) = body_category.filter(|c| *c != BnErrorCategory::Unknown) {
        known
    } else if let Some(from_status) = status_category {
        from_status
    } else {
        BnErrorCategory::Unknown
    };
    BnHttpError {
        http_status,
        body: parsed_body,
        parse_error,
        category,
        class: category.class(),
    }
}

/// Suggested delay in milliseconds before retry `attempt` (0-based).
///
/// Exponential backoff with a hard cap, computed with saturating
/// arithmetic so a huge attempt count can never overflow. Rate limits
/// start higher and cap higher than ordinary transient failures. Fatal
/// failures return `None`: there is no delay after which the identical
/// request starts working. Callers should add their own jitter.
pub fn suggested_retry_delay_ms(class: BnErrorClass, attempt: u32) -> Option<u64> {
    let (base_ms, cap_ms) = match class {
        BnErrorClass::Retryable => (250_u64, 30_000_u64),
        BnErrorClass::RateLimited => (1_000_u64, 60_000_u64),
        BnErrorClass::Fatal => return None,
    };
    let shift = attempt.min(10);
    let multiplier = 1_u64.checked_shl(shift).unwrap_or(u64::MAX);
    Some(base_ms.saturating_mul(multiplier).min(cap_ms))
}

/// Parse a numeric `Retry-After` header value into seconds.
///
/// Only the delta-seconds form is supported; an HTTP-date value, junk, or
/// an empty value returns `None` so the caller falls back to
/// [`suggested_retry_delay_ms`]. Values are capped at one hour so a bogus
/// header cannot park a caller forever.
pub fn parse_retry_after_seconds(value: &str) -> Option<u64> {
    let trimmed = value.trim();
    if trimmed.is_empty() || !trimmed.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    trimmed.parse::<u64>().ok().map(|secs| secs.min(3_600))
}

/// Parse a Binance error body of the form `{"code":-1121,"msg":"..."}`.
///
/// Tolerant where real responses vary: fields may appear in any order,
/// extra fields (including nested objects and arrays) are skipped, `code`
/// may be a JSON string holding an integer, and a missing or `null` `msg`
/// yields an empty message. Strict where guessing would be dangerous: an
/// empty body, a non-object body, a missing or non-integer `code`, and
/// trailing garbage are all errors. Never panics on malformed input.
pub fn parse_bn_error_body(input: &str) -> Result<BnErrorBody, BnErrorParseError> {
    if input.trim().is_empty() {
        return Err(BnErrorParseError::Empty);
    }
    let mut scanner = BnJsonScanner::for_input(input);
    scanner.skip_ws();
    if scanner.peek() != Some('{') {
        return Err(BnErrorParseError::NotObject);
    }
    scanner.bump();
    let mut code: Option<i64> = None;
    let mut msg = String::new();
    let mut after_comma = false;
    loop {
        scanner.skip_ws();
        if scanner.peek() == Some('}') {
            if after_comma {
                // Trailing comma: {"code":-1121,} is not valid JSON.
                return Err(BnErrorParseError::Malformed);
            }
            scanner.bump();
            break;
        }
        let key = scanner.parse_json_string()?;
        scanner.skip_ws();
        scanner.expect_char(':')?;
        scanner.skip_ws();
        if key == "code" {
            code = Some(scanner.parse_code_value()?);
        } else if key == "msg" {
            if scanner.peek() == Some('"') {
                msg = scanner.parse_json_string()?;
            } else {
                // Tolerate null or a non-string msg by skipping the value.
                scanner.skip_value_at_depth(0)?;
                msg = String::new();
            }
        } else {
            scanner.skip_value_at_depth(0)?;
        }
        after_comma = false;
        scanner.skip_ws();
        match scanner.peek() {
            Some(',') => {
                scanner.bump();
                after_comma = true;
                continue;
            }
            Some('}') => {
                scanner.bump();
                break;
            }
            _ => return Err(BnErrorParseError::Malformed),
        }
    }
    scanner.skip_ws();
    if scanner.peek().is_some() {
        return Err(BnErrorParseError::TrailingData);
    }
    match code {
        Some(value) => Ok(BnErrorBody { code: value, msg }),
        None => Err(BnErrorParseError::MissingCode),
    }
}

/// Best-effort parse: `Some` body when parseable, `None` otherwise.
pub fn try_parse_bn_error_body(input: &str) -> Option<BnErrorBody> {
    parse_bn_error_body(input).ok()
}

/// Value of one hexadecimal digit, for `\uXXXX` string escapes.
pub fn hex_value(c: char) -> Option<u32> {
    c.to_digit(16)
}

/// Minimal character scanner for the one JSON shape this module reads.
///
/// Exposed (like everything here) so the module stays fully standalone,
/// but callers should normally use [`parse_bn_error_body`] instead.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BnJsonScanner {
    /// Input characters; indexing is always bounds-checked via `get`.
    pub chars: Vec<char>,
    /// Index of the next character to consume.
    pub pos: usize,
}

impl BnJsonScanner {
    /// Build a scanner over `input`.
    pub fn for_input(input: &str) -> Self {
        Self {
            chars: input.chars().collect(),
            pos: 0,
        }
    }

    /// Next character without consuming it.
    pub fn peek(&self) -> Option<char> {
        self.chars.get(self.pos).copied()
    }

    /// Consume and return the next character, if any.
    pub fn bump(&mut self) -> Option<char> {
        let current = self.peek()?;
        self.pos = self.pos.saturating_add(1);
        Some(current)
    }

    /// Skip JSON whitespace (space, tab, carriage return, line feed).
    pub fn skip_ws(&mut self) {
        while matches!(self.peek(), Some(' ' | '\t' | '\r' | '\n')) {
            self.bump();
        }
    }

    /// Consume `expected` or fail with [`BnErrorParseError::Malformed`].
    pub fn expect_char(&mut self, expected: char) -> Result<(), BnErrorParseError> {
        if self.bump() == Some(expected) {
            Ok(())
        } else {
            Err(BnErrorParseError::Malformed)
        }
    }

    /// Parse a JSON string, resolving escapes including `\uXXXX` and
    /// UTF-16 surrogate pairs. Lone surrogates become U+FFFD.
    pub fn parse_json_string(&mut self) -> Result<String, BnErrorParseError> {
        if self.bump() != Some('"') {
            return Err(BnErrorParseError::InvalidString);
        }
        let mut out = String::new();
        loop {
            let c = self.bump().ok_or(BnErrorParseError::InvalidString)?;
            match c {
                '"' => return Ok(out),
                '\\' => {
                    let esc = self.bump().ok_or(BnErrorParseError::InvalidString)?;
                    match esc {
                        '"' => out.push('"'),
                        '\\' => out.push('\\'),
                        '/' => out.push('/'),
                        'b' => out.push('\u{0008}'),
                        'f' => out.push('\u{000c}'),
                        'n' => out.push('\n'),
                        'r' => out.push('\r'),
                        't' => out.push('\t'),
                        'u' => out.push(self.parse_unicode_escape()?),
                        _ => return Err(BnErrorParseError::InvalidString),
                    }
                }
                _ => out.push(c),
            }
        }
    }

    /// Parse the four hex digits after `\u`, joining a surrogate pair
    /// when a high surrogate is immediately followed by `\uDC00`-`\uDFFF`.
    pub fn parse_unicode_escape(&mut self) -> Result<char, BnErrorParseError> {
        let first = self.parse_hex4()?;
        if (0xD800..0xDC00).contains(&first) {
            let saved = self.pos;
            let paired = if self.bump() == Some('\\') && self.bump() == Some('u') {
                match self.parse_hex4() {
                    Ok(second) if (0xDC00..0xE000).contains(&second) => {
                        let combined = 0x1_0000 + ((first - 0xD800) << 10) + (second - 0xDC00);
                        char::from_u32(combined)
                    }
                    _ => None,
                }
            } else {
                None
            };
            if let Some(c) = paired {
                return Ok(c);
            }
            self.pos = saved;
            return Ok('\u{fffd}');
        }
        Ok(char::from_u32(first).unwrap_or('\u{fffd}'))
    }

    /// Parse exactly four hexadecimal digits into a value.
    pub fn parse_hex4(&mut self) -> Result<u32, BnErrorParseError> {
        let mut value: u32 = 0;
        for _ in 0..4 {
            let c = self.bump().ok_or(BnErrorParseError::InvalidString)?;
            let digit = hex_value(c).ok_or(BnErrorParseError::InvalidString)?;
            value = value.saturating_mul(16).saturating_add(digit);
        }
        Ok(value)
    }

    /// Parse a `code` value: a JSON integer, or a string holding one.
    pub fn parse_code_value(&mut self) -> Result<i64, BnErrorParseError> {
        self.skip_ws();
        if self.peek() == Some('"') {
            let text = self.parse_json_string()?;
            return text
                .trim()
                .parse::<i64>()
                .map_err(|_| BnErrorParseError::InvalidCode);
        }
        let mut token = String::new();
        while let Some(c) = self.peek() {
            if c.is_ascii_digit() || c == '-' || c == '+' {
                token.push(c);
                self.bump();
            } else {
                break;
            }
        }
        if token.is_empty() {
            return Err(BnErrorParseError::InvalidCode);
        }
        token
            .parse::<i64>()
            .map_err(|_| BnErrorParseError::InvalidCode)
    }

    /// Skip one JSON value of any shape, refusing absurd nesting depth.
    pub fn skip_value_at_depth(&mut self, depth: u32) -> Result<(), BnErrorParseError> {
        if depth > 32 {
            return Err(BnErrorParseError::Malformed);
        }
        self.skip_ws();
        match self.peek() {
            Some('"') => {
                self.parse_json_string()?;
                Ok(())
            }
            Some('{') => {
                self.bump();
                loop {
                    self.skip_ws();
                    if self.peek() == Some('}') {
                        self.bump();
                        return Ok(());
                    }
                    self.parse_json_string()?;
                    self.skip_ws();
                    self.expect_char(':')?;
                    self.skip_value_at_depth(depth.saturating_add(1))?;
                    self.skip_ws();
                    match self.peek() {
                        Some(',') => {
                            self.bump();
                        }
                        Some('}') => {
                            self.bump();
                            return Ok(());
                        }
                        _ => return Err(BnErrorParseError::Malformed),
                    }
                }
            }
            Some('[') => {
                self.bump();
                loop {
                    self.skip_ws();
                    if self.peek() == Some(']') {
                        self.bump();
                        return Ok(());
                    }
                    self.skip_value_at_depth(depth.saturating_add(1))?;
                    self.skip_ws();
                    match self.peek() {
                        Some(',') => {
                            self.bump();
                        }
                        Some(']') => {
                            self.bump();
                            return Ok(());
                        }
                        _ => return Err(BnErrorParseError::Malformed),
                    }
                }
            }
            Some(_) => {
                // Number, true, false, or null: consume up to a delimiter.
                let mut consumed = false;
                while let Some(c) = self.peek() {
                    if c == ',' || c == '}' || c == ']' || c.is_whitespace() {
                        break;
                    }
                    consumed = true;
                    self.bump();
                }
                if consumed {
                    Ok(())
                } else {
                    Err(BnErrorParseError::Malformed)
                }
            }
            None => Err(BnErrorParseError::Malformed),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_standard_error_body() {
        let body = parse_bn_error_body(r#"{"code":-1121,"msg":"Invalid symbol."}"#)
            .expect("standard body parses");
        assert_eq!(body.code, -1121);
        assert_eq!(body.msg, "Invalid symbol.");
        assert_eq!(body.category(), BnErrorCategory::InvalidMarket);
        assert!(body.is_fatal());
    }

    #[test]
    fn parses_reordered_and_spaced_fields() {
        let input = "  { \"msg\" : \"Too many requests.\" , \"code\" : -1003 }  ";
        let body = parse_bn_error_body(input).expect("reordered body parses");
        assert_eq!(body.code, -1003);
        assert_eq!(body.class(), BnErrorClass::RateLimited);
        assert!(body.is_retryable());
    }

    #[test]
    fn parses_escaped_and_unicode_message() {
        let input = r#"{"code":-1100,"msg":"Illegal \"chars\" \u00e9 \ud83d\ude00"}"#;
        let body = parse_bn_error_body(input).expect("escaped body parses");
        assert_eq!(body.msg, "Illegal \"chars\" \u{e9} \u{1f600}");
        assert_eq!(body.category(), BnErrorCategory::InvalidRequest);
    }

    #[test]
    fn parses_string_code_and_skips_extra_fields() {
        let input = r#"{"code":"-1007","msg":"Timeout.","extra":{"a":[1,{"b":true}]}}"#;
        let body = parse_bn_error_body(input).expect("extra fields are skipped");
        assert_eq!(body.code, -1007);
        assert_eq!(body.category(), BnErrorCategory::Timeout);
        assert!(body.is_retryable());
    }

    #[test]
    fn missing_msg_yields_empty_message() {
        let body = parse_bn_error_body(r#"{"code":-1016}"#).expect("code-only parses");
        assert_eq!(body.msg, "");
        assert_eq!(body.summary(), "Binance error -1016");
        let null_msg =
            parse_bn_error_body(r#"{"code":-1016,"msg":null}"#).expect("null msg parses");
        assert_eq!(null_msg.msg, "");
    }

    #[test]
    fn rejects_empty_non_object_and_missing_code() {
        assert_eq!(parse_bn_error_body(""), Err(BnErrorParseError::Empty));
        assert_eq!(parse_bn_error_body("   "), Err(BnErrorParseError::Empty));
        assert_eq!(
            parse_bn_error_body("<html>Bad Gateway</html>"),
            Err(BnErrorParseError::NotObject)
        );
        assert_eq!(
            parse_bn_error_body(r#"{"msg":"no code here"}"#),
            Err(BnErrorParseError::MissingCode)
        );
        assert_eq!(
            parse_bn_error_body("{}"),
            Err(BnErrorParseError::MissingCode)
        );
    }

    #[test]
    fn rejects_malformed_bodies_without_panicking() {
        for input in [
            "{",
            r#"{"code":}"#,
            r#"{"code":-1121"#,
            r#"{"code":"abc","msg":"x"}"#,
            r#"{"code":-1121.5,"msg":"x"}"#,
            r#"{"code":-1121,"msg":"unterminated}"#,
            r#"{"code":-1121,}"#,
        ] {
            assert!(parse_bn_error_body(input).is_err(), "input: {input}");
        }
        assert_eq!(
            parse_bn_error_body(r#"{"code":-1121,"msg":"x"} trailing"#),
            Err(BnErrorParseError::TrailingData)
        );
    }

    #[test]
    fn classifies_retryable_codes() {
        for code in [-1000, -1001, -1006, -1007, -1016, -1021] {
            assert!(is_retryable_code(code), "code {code}");
            assert_eq!(class_for_code(code), BnErrorClass::Retryable);
        }
        assert_eq!(class_for_code(-1003), BnErrorClass::RateLimited);
        assert_eq!(class_for_code(-1015), BnErrorClass::RateLimited);
        assert!(is_retryable_code(-1003));
    }

    #[test]
    fn classifies_fatal_codes() {
        for code in [-1002, -1022, -1102, -1111, -1120, -1121, -2010, -2015] {
            assert!(is_fatal_code(code), "code {code}");
            assert_eq!(class_for_code(code), BnErrorClass::Fatal);
        }
        // Unknown codes are fatal on their own: never retry blindly.
        assert_eq!(category_for_code(-9999), BnErrorCategory::Unknown);
        assert!(is_fatal_code(-9999));
        assert!(is_fatal_code(0));
    }

    #[test]
    fn http_status_classification() {
        assert_eq!(class_for_http_status(429), BnErrorClass::RateLimited);
        assert_eq!(class_for_http_status(418), BnErrorClass::RateLimited);
        assert_eq!(class_for_http_status(503), BnErrorClass::Retryable);
        assert_eq!(class_for_http_status(408), BnErrorClass::Retryable);
        assert_eq!(class_for_http_status(400), BnErrorClass::Fatal);
        assert_eq!(category_for_http_status(403), BnErrorCategory::Auth);
    }

    #[test]
    fn combined_classification_precedence() {
        // Rate-limit status wins even over a fatal-looking body.
        let limited = classify_http_error(Some(429), r#"{"code":-1121,"msg":"Invalid symbol."}"#);
        assert_eq!(limited.class, BnErrorClass::RateLimited);
        assert!(limited.is_retryable());

        // A recognised code beats the generic status.
        let bad_symbol =
            classify_http_error(Some(400), r#"{"code":-1121,"msg":"Invalid symbol."}"#);
        assert_eq!(bad_symbol.category, BnErrorCategory::InvalidMarket);
        assert!(bad_symbol.is_fatal());

        // An HTML gateway page has no body; the status decides.
        let gateway = classify_http_error(Some(502), "<html>Bad Gateway</html>");
        assert_eq!(gateway.class, BnErrorClass::Retryable);
        assert_eq!(gateway.parse_error, Some(BnErrorParseError::NotObject));

        // Neither signal: unknown and fatal.
        let unknown = classify_http_error(None, "");
        assert_eq!(unknown.category, BnErrorCategory::Unknown);
        assert!(unknown.is_fatal());
    }

    #[test]
    fn backoff_grows_and_caps() {
        assert_eq!(
            suggested_retry_delay_ms(BnErrorClass::Retryable, 0),
            Some(250)
        );
        assert_eq!(
            suggested_retry_delay_ms(BnErrorClass::Retryable, 2),
            Some(1_000)
        );
        assert_eq!(
            suggested_retry_delay_ms(BnErrorClass::Retryable, 100),
            Some(30_000)
        );
        assert_eq!(
            suggested_retry_delay_ms(BnErrorClass::RateLimited, 0),
            Some(1_000)
        );
        assert_eq!(
            suggested_retry_delay_ms(BnErrorClass::RateLimited, u32::MAX),
            Some(60_000)
        );
        assert_eq!(suggested_retry_delay_ms(BnErrorClass::Fatal, 0), None);
    }

    #[test]
    fn retry_after_parsing() {
        assert_eq!(parse_retry_after_seconds("120"), Some(120));
        assert_eq!(parse_retry_after_seconds(" 30 "), Some(30));
        assert_eq!(parse_retry_after_seconds("999999"), Some(3_600));
        assert_eq!(parse_retry_after_seconds(""), None);
        assert_eq!(parse_retry_after_seconds("-5"), None);
        assert_eq!(
            parse_retry_after_seconds("Wed, 21 Oct 2015 07:28:00 GMT"),
            None
        );
    }

    #[test]
    fn summary_and_display_are_stable() {
        let error = classify_http_error(Some(400), r#"{"code":-1121,"msg":"Invalid symbol."}"#);
        assert_eq!(
            error.summary(),
            "HTTP 400 (fatal): Binance error -1121: Invalid symbol."
        );
        assert_eq!(BnErrorClass::RateLimited.to_string(), "rate_limited");
        assert_eq!(
            try_parse_bn_error_body(r#"{"code":-1001,"msg":"Disconnected."}"#)
                .map(|body| body.code),
            Some(-1001)
        );
        assert_eq!(try_parse_bn_error_body("not json"), None);
    }
}
