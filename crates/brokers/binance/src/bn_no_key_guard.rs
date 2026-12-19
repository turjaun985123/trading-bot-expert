//! Guard that rejects request parameters carrying credential or signing fields.
//!
//! Step 3 of Trading Bot Expert talks only to the Binance Spot testnet with
//! public, unsigned market-data requests. No API key exists in this program,
//! no request is ever signed, and no order can be placed. This module is the
//! last line of defence for that rule: before a request is built, its
//! parameter names (and header names) are checked here, and any field that
//! belongs to Binance's signed-request scheme — an API key, a signature, a
//! signing `timestamp`, `recvWindow`, or a secret — causes rejection.
//!
//! The check is deliberately strict and name-based:
//!
//! * Names are normalised before comparison: surrounding whitespace is
//!   trimmed, percent-escapes are decoded (repeatedly, a bounded number of
//!   times, so double-encoded names cannot slip through), case is folded,
//!   and every non-alphanumeric separator (`_`, `-`, `.`, spaces) is removed.
//!   `apiKey`, `api_key`, `API-KEY`, and `api%5Fkey` therefore all classify
//!   the same way.
//! * Matching is exact after normalisation, never substring-based, so
//!   legitimate public parameters such as `startTime`, `endTime`, `symbol`,
//!   `interval`, and `limit` are untouched, while `timestamp` is refused.
//! * Values are never inspected, stored, or echoed. A violation records only
//!   the offending field *name* and its position, so a rejected secret value
//!   cannot leak into logs or error messages through this module.
//! * Malformed input (empty names, stray separators, broken percent
//!   escapes) never panics; an empty parameter name is itself a violation.
//!
//! This module is pure logic: no network, no file I/O, no credentials.

use std::fmt;

/// A category of forbidden credential or signing field.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ForbiddenField {
    /// An API key, e.g. `apiKey` or the `X-MBX-APIKEY` header.
    ApiKey,
    /// An API secret or private key used to sign requests.
    ApiSecret,
    /// A request signature, e.g. `signature`.
    Signature,
    /// The signing timestamp required by signed endpoints.
    Timestamp,
    /// The `recvWindow` validity window of a signed request.
    RecvWindow,
    /// A generic authentication field, e.g. `Authorization`.
    Authorization,
    /// An empty parameter name, which is malformed and refused outright.
    EmptyName,
}

impl ForbiddenField {
    /// Canonical display name of this forbidden field category.
    pub fn as_str(&self) -> &'static str {
        match self {
            ForbiddenField::ApiKey => "apiKey",
            ForbiddenField::ApiSecret => "apiSecret",
            ForbiddenField::Signature => "signature",
            ForbiddenField::Timestamp => "timestamp",
            ForbiddenField::RecvWindow => "recvWindow",
            ForbiddenField::Authorization => "authorization",
            ForbiddenField::EmptyName => "(empty name)",
        }
    }

    /// Short human-readable explanation of why the field is refused.
    pub fn reason(&self) -> &'static str {
        match self {
            ForbiddenField::ApiKey => "API keys are not used by this program",
            ForbiddenField::ApiSecret => "API secrets are not used by this program",
            ForbiddenField::Signature => "signed requests are not permitted",
            ForbiddenField::Timestamp => "signing timestamps are not permitted",
            ForbiddenField::RecvWindow => "signed-request windows are not permitted",
            ForbiddenField::Authorization => "authorization credentials are not permitted",
            ForbiddenField::EmptyName => "parameter name is empty",
        }
    }
}

impl fmt::Display for ForbiddenField {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// One forbidden field found in a parameter or header list.
///
/// Only the field name is recorded, never its value, so secrets cannot leak
/// through diagnostics built from violations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParamViolation {
    /// Zero-based position of the offending entry in the checked list.
    pub index: usize,
    /// The field name exactly as supplied by the caller.
    pub raw_name: String,
    /// The forbidden category the name classified as.
    pub field: ForbiddenField,
}

impl fmt::Display for ParamViolation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "parameter {} {:?} rejected: {}",
            self.index,
            self.raw_name,
            self.field.reason()
        )
    }
}

/// The outcome of checking a list of parameter or header names.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GuardReport {
    /// Every violation found, in input order. Empty means clean.
    pub violations: Vec<ParamViolation>,
}

impl GuardReport {
    /// Returns `true` when no forbidden field was found.
    pub fn is_clean(&self) -> bool {
        self.violations.is_empty()
    }

    /// Number of violations found.
    pub fn violation_count(&self) -> usize {
        self.violations.len()
    }

    /// The first violation found, if any.
    pub fn first_violation(&self) -> Option<&ParamViolation> {
        self.violations.first()
    }

    /// Converts the report into `Ok(())` when clean, or a [`GuardError`]
    /// carrying every violation when not.
    pub fn ensure_clean(self) -> Result<(), GuardError> {
        if self.violations.is_empty() {
            Ok(())
        } else {
            Err(GuardError {
                violations: self.violations,
            })
        }
    }
}

/// Error returned when a request carries forbidden credential/signing fields.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GuardError {
    /// Every violation that caused the rejection, in input order.
    pub violations: Vec<ParamViolation>,
}

impl GuardError {
    /// Number of violations that caused the rejection.
    pub fn violation_count(&self) -> usize {
        self.violations.len()
    }
}

impl fmt::Display for GuardError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "request rejected: {} forbidden credential/signing field(s)",
            self.violations.len()
        )?;
        for violation in &self.violations {
            write!(f, "; {violation}")?;
        }
        Ok(())
    }
}

impl std::error::Error for GuardError {}

/// Canonical forbidden field names, for documentation and diagnostics.
///
/// Classification accepts many spellings of each of these (see the module
/// docs); this list is the readable, canonical form only.
pub fn forbidden_field_names() -> &'static [&'static str] {
    &[
        "apiKey",
        "X-MBX-APIKEY",
        "apiSecret",
        "secretKey",
        "signature",
        "timestamp",
        "recvWindow",
        "authorization",
    ]
}

/// Classifies a single parameter or header name.
///
/// Returns `Some(field)` when the name denotes a credential or signing
/// field (or is empty), and `None` when it is an ordinary public parameter.
pub fn classify_field(name: &str) -> Option<ForbiddenField> {
    let normalized = normalize_name(name);
    if normalized.is_empty() {
        return Some(ForbiddenField::EmptyName);
    }
    let field = match normalized.as_str() {
        "apikey" | "xmbxapikey" | "accesskey" | "publickey" => ForbiddenField::ApiKey,
        "apisecret" | "secretkey" | "secret" | "privatekey" | "signingkey" => {
            ForbiddenField::ApiSecret
        }
        "signature" | "sign" | "sig" | "hmac" => ForbiddenField::Signature,
        "timestamp" | "xmbxtimestamp" | "servertime" => ForbiddenField::Timestamp,
        "recvwindow" => ForbiddenField::RecvWindow,
        "authorization" | "auth" | "accesstoken" | "token" | "password" | "passphrase" => {
            ForbiddenField::Authorization
        }
        _ => return None,
    };
    Some(field)
}

/// Checks a list of parameter names, reporting every forbidden one.
pub fn check_param_names(names: &[&str]) -> GuardReport {
    let mut violations = Vec::new();
    for (index, name) in names.iter().enumerate() {
        if let Some(field) = classify_field(name) {
            violations.push(ParamViolation {
                index,
                raw_name: (*name).to_string(),
                field,
            });
        }
    }
    GuardReport { violations }
}

/// Checks `(name, value)` request parameters by name only.
///
/// Values are never inspected or retained, so a secret value cannot leak
/// into the report.
pub fn check_params(params: &[(&str, &str)]) -> GuardReport {
    let mut violations = Vec::new();
    for (index, (name, _value)) in params.iter().enumerate() {
        if let Some(field) = classify_field(name) {
            violations.push(ParamViolation {
                index,
                raw_name: (*name).to_string(),
                field,
            });
        }
    }
    GuardReport { violations }
}

/// Checks `(name, value)` HTTP headers by name only.
///
/// This catches credential headers such as `X-MBX-APIKEY` and
/// `Authorization` even if they bypass the parameter list.
pub fn check_headers(headers: &[(&str, &str)]) -> GuardReport {
    check_params(headers)
}

/// Checks the parameter names inside a URL query string.
///
/// A leading `?` and any `#fragment` are ignored. Pairs are split on `&`
/// (and `;`), each name is taken before the first `=`, and percent-encoded
/// names are decoded during classification. Empty segments between
/// separators are ignored; a segment with an empty name (`=value`) is a
/// violation. Values are never inspected or retained.
pub fn check_query_string(query: &str) -> GuardReport {
    let without_fragment = query.split_once('#').map_or(query, |(before, _)| before);
    let body = without_fragment
        .strip_prefix('?')
        .unwrap_or(without_fragment);
    let mut violations = Vec::new();
    let mut index = 0usize;
    for segment in body.split(['&', ';']) {
        if segment.is_empty() {
            continue;
        }
        let name = segment.split_once('=').map_or(segment, |(name, _)| name);
        if let Some(field) = classify_field(name) {
            violations.push(ParamViolation {
                index,
                raw_name: name.to_string(),
                field,
            });
        }
        index = index.saturating_add(1);
    }
    GuardReport { violations }
}

/// Convenience gate: `Ok(())` only when no parameter is a credential or
/// signing field.
pub fn ensure_no_signing_fields(params: &[(&str, &str)]) -> Result<(), GuardError> {
    check_params(params).ensure_clean()
}

/// Convenience gate for headers: `Ok(())` only when no header carries a
/// credential.
pub fn ensure_no_credential_headers(headers: &[(&str, &str)]) -> Result<(), GuardError> {
    check_headers(headers).ensure_clean()
}

/// Convenience gate for a raw query string: `Ok(())` only when it contains
/// no credential or signing field.
pub fn ensure_query_string_clean(query: &str) -> Result<(), GuardError> {
    check_query_string(query).ensure_clean()
}

/// Normalises a field name for exact comparison: percent-decodes it (a
/// bounded number of passes, so double-encoding cannot hide a name), folds
/// case, and drops every non-alphanumeric character.
fn normalize_name(name: &str) -> String {
    let mut decoded = name.trim().to_string();
    for _ in 0..3 {
        let next = percent_decode(&decoded);
        if next == decoded {
            break;
        }
        decoded = next;
    }
    let mut normalized = String::with_capacity(decoded.len());
    for ch in decoded.chars() {
        for lower in ch.to_lowercase() {
            if lower.is_alphanumeric() {
                normalized.push(lower);
            }
        }
    }
    normalized
}

/// Decodes `%XX` escapes and `+` (as a space). Malformed escapes are kept
/// literally; this function never fails and never panics.
fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0usize;
    while i < bytes.len() {
        match bytes[i] {
            b'%' if i + 2 < bytes.len() => {
                let hi = hex_value(bytes[i + 1]);
                let lo = hex_value(bytes[i + 2]);
                match (hi, lo) {
                    (Some(hi), Some(lo)) => {
                        out.push(hi.saturating_mul(16).saturating_add(lo));
                        i += 3;
                    }
                    _ => {
                        out.push(bytes[i]);
                        i += 1;
                    }
                }
            }
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            byte => {
                out.push(byte);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Value of a single hexadecimal digit, or `None` for non-hex bytes.
fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn public_klines_params_are_clean() {
        let params = [
            ("symbol", "BTCUSDT"),
            ("interval", "15m"),
            ("limit", "100"),
            ("startTime", "1700000000000"),
            ("endTime", "1700003600000"),
            ("timeZone", "0"),
        ];
        let report = check_params(&params);
        assert!(report.is_clean());
        assert_eq!(report.violation_count(), 0);
        assert!(ensure_no_signing_fields(&params).is_ok());
    }

    #[test]
    fn api_key_spellings_are_rejected() {
        for name in [
            "apiKey",
            "api_key",
            "API-KEY",
            " api.key ",
            "X-MBX-APIKEY",
            "x-mbx-apikey",
        ] {
            assert_eq!(classify_field(name), Some(ForbiddenField::ApiKey), "{name}");
        }
    }

    #[test]
    fn signature_timestamp_and_recv_window_are_rejected() {
        let params = [
            ("symbol", "BTCUSDT"),
            ("timestamp", "1700000000000"),
            ("recvWindow", "5000"),
            ("signature", "deadbeef"),
        ];
        let report = check_params(&params);
        assert!(!report.is_clean());
        assert_eq!(report.violation_count(), 3);
        let fields: Vec<ForbiddenField> = report.violations.iter().map(|v| v.field).collect();
        assert_eq!(
            fields,
            vec![
                ForbiddenField::Timestamp,
                ForbiddenField::RecvWindow,
                ForbiddenField::Signature,
            ]
        );
        assert_eq!(report.violations[0].index, 1);
        assert!(ensure_no_signing_fields(&params).is_err());
    }

    #[test]
    fn secrets_and_authorization_headers_are_rejected() {
        assert_eq!(classify_field("apiSecret"), Some(ForbiddenField::ApiSecret));
        assert_eq!(
            classify_field("secret_key"),
            Some(ForbiddenField::ApiSecret)
        );
        let headers = [
            ("Accept", "application/json"),
            ("Authorization", "Bearer example"),
            ("X-MBX-APIKEY", "example"),
        ];
        let report = check_headers(&headers);
        assert_eq!(report.violation_count(), 2);
        assert!(ensure_no_credential_headers(&headers).is_err());
    }

    #[test]
    fn query_string_is_checked_including_encoded_names() {
        assert!(ensure_query_string_clean("?symbol=BTCUSDT&interval=15m&limit=100").is_ok());
        // `api%5Fkey` decodes to `api_key`; `%2574imestamp` is a
        // double-encoded `timestamp`.
        let report = check_query_string("symbol=BTCUSDT&api%5Fkey=x&%2574imestamp=1#frag");
        assert_eq!(report.violation_count(), 2);
        assert_eq!(report.violations[0].field, ForbiddenField::ApiKey);
        assert_eq!(report.violations[1].field, ForbiddenField::Timestamp);
        assert!(ensure_query_string_clean("symbol=BTCUSDT&signature=abc").is_err());
    }

    #[test]
    fn similar_but_legitimate_names_pass() {
        // Exact matching after normalisation: none of these is a signing
        // field, despite sharing substrings with forbidden names.
        for name in [
            "startTime",
            "endTime",
            "signal",
            "symbol",
            "keys",
            "authorship",
        ] {
            assert_eq!(classify_field(name), None, "{name}");
        }
    }

    #[test]
    fn empty_and_malformed_input_never_panics() {
        assert_eq!(classify_field(""), Some(ForbiddenField::EmptyName));
        assert_eq!(classify_field("  --  "), Some(ForbiddenField::EmptyName));
        assert!(check_params(&[]).is_clean());
        assert!(check_query_string("").is_clean());
        assert!(check_query_string("?&&;").is_clean());
        assert_eq!(check_query_string("=value").violation_count(), 1);
        assert_eq!(
            check_query_string("symbol=%zz&limit=%").violation_count(),
            0
        );
        assert_eq!(check_param_names(&["symbol", ""]).violation_count(), 1);
    }

    #[test]
    fn error_message_names_fields_but_never_values() {
        let params = [("apiKey", "super-secret-value"), ("signature", "abc123")];
        let error = ensure_no_signing_fields(&params).expect_err("must reject");
        assert_eq!(error.violation_count(), 2);
        let message = error.to_string();
        assert!(message.contains("apiKey"));
        assert!(message.contains("signature"));
        assert!(!message.contains("super-secret-value"));
        assert!(!message.contains("abc123"));
    }

    #[test]
    fn canonical_names_all_classify_as_forbidden() {
        for name in forbidden_field_names() {
            assert!(classify_field(name).is_some(), "{name}");
        }
        assert_eq!(ForbiddenField::ApiKey.as_str(), "apiKey");
        assert_eq!(ForbiddenField::Timestamp.to_string(), "timestamp");
    }
}
