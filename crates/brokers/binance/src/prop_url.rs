//! Testnet URL construction invariants for the Binance Spot testnet adapter.
//!
//! This module is the single place where request URLs are assembled, and it
//! is deliberately incapable of producing a live-trading URL:
//!
//! * The scheme is always `https` and the host is always exactly
//!   `testnet.binance.vision`. There is no parameter, environment variable,
//!   or fallback that can substitute another host.
//! * Paths must be absolute, canonical, and free of dot segments, double
//!   slashes, fragments, embedded queries, backslashes, whitespace, and
//!   percent-encoding (which could smuggle an encoded traversal).
//! * Query strings are canonical `key=value` pairs joined by `&`. Values
//!   supplied through [`build_with_params`] are percent-encoded, so a value
//!   can never inject an extra parameter, a fragment, or a new path.
//! * Userinfo (`user@host`), explicit ports, trailing-dot hosts, and
//!   look-alike hosts such as a testnet name used as a subdomain of another
//!   domain are all rejected by [`is_testnet_url`].
//!
//! The module is std-only, performs no network access, and holds no
//! credentials. Every builder either returns a URL satisfying
//! [`is_testnet_url`] or returns an error; it never returns a best-effort
//! string.

use std::fmt;

/// The only host this adapter may ever address: the Binance Spot testnet.
pub const TESTNET_HOST: &str = "testnet.binance.vision";

/// Canonical base URL for every testnet request, with no trailing slash.
pub const TESTNET_BASE_URL: &str = "https://testnet.binance.vision";

/// Maximum accepted length, in bytes, of a request path.
pub const MAX_PATH_LEN: usize = 512;

/// Maximum accepted length, in bytes, of a (percent-encoded) query string.
pub const MAX_QUERY_LEN: usize = 1024;

/// Maximum accepted number of query parameters in one request.
pub const MAX_PARAM_COUNT: usize = 64;

/// Maximum accepted length, in bytes, of a complete constructed URL.
pub const MAX_URL_LEN: usize = 2048;

/// Why a path, query, or URL was rejected.
///
/// Rejection is always total: no partially built URL is returned alongside
/// an error, so a caller cannot accidentally send a malformed request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UrlError {
    /// The path was empty; a path such as `/api/v3/ping` is required.
    EmptyPath,
    /// The path exceeded [`MAX_PATH_LEN`] bytes.
    PathTooLong,
    /// The path did not start with `/`.
    MissingLeadingSlash,
    /// The path contained `//`, which could be read as an authority.
    DoubleSlash,
    /// The path contained a `.` or `..` segment.
    DotSegment,
    /// The path contained a character outside the canonical path alphabet.
    InvalidPathChar(char),
    /// The path contained `?`; pass the query separately instead.
    QueryInPath,
    /// A `#` fragment was present; fragments are never sent to a server.
    FragmentNotAllowed,
    /// A query was supplied but was empty, which would leave a bare `?`.
    EmptyQuery,
    /// The query exceeded [`MAX_QUERY_LEN`] bytes.
    QueryTooLong,
    /// The query was not canonical `key=value` pairs joined by `&`.
    InvalidQuery,
    /// A parameter key was empty or held characters outside its alphabet.
    InvalidParamKey,
    /// A parameter value contained a control character.
    InvalidParamValue,
    /// More than [`MAX_PARAM_COUNT`] parameters were supplied.
    TooManyParams,
    /// The complete URL would exceed [`MAX_URL_LEN`] bytes.
    UrlTooLong,
    /// The URL was not a canonical testnet URL.
    NotTestnetUrl,
}

impl fmt::Display for UrlError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyPath => write!(f, "path must not be empty"),
            Self::PathTooLong => write!(f, "path exceeds {MAX_PATH_LEN} bytes"),
            Self::MissingLeadingSlash => write!(f, "path must start with '/'"),
            Self::DoubleSlash => write!(f, "path must not contain '//'"),
            Self::DotSegment => write!(f, "path must not contain '.' or '..' segments"),
            Self::InvalidPathChar(ch) => write!(f, "path contains invalid character {ch:?}"),
            Self::QueryInPath => write!(f, "path must not contain '?'; pass query separately"),
            Self::FragmentNotAllowed => write!(f, "URL fragments are not allowed"),
            Self::EmptyQuery => write!(f, "query must not be empty"),
            Self::QueryTooLong => write!(f, "query exceeds {MAX_QUERY_LEN} bytes"),
            Self::InvalidQuery => write!(f, "query is not canonical key=value pairs"),
            Self::InvalidParamKey => write!(f, "parameter key is empty or invalid"),
            Self::InvalidParamValue => write!(f, "parameter value contains a control character"),
            Self::TooManyParams => write!(f, "more than {MAX_PARAM_COUNT} parameters"),
            Self::UrlTooLong => write!(f, "URL exceeds {MAX_URL_LEN} bytes"),
            Self::NotTestnetUrl => write!(f, "URL is not a canonical testnet URL"),
        }
    }
}

impl std::error::Error for UrlError {}

/// Returns `true` for RFC 3986 unreserved bytes: `A-Z a-z 0-9 - _ . ~`.
///
/// These bytes never need percent-encoding and are the only bytes allowed
/// verbatim in a canonical path segment or query value.
pub fn is_unreserved_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~')
}

/// Returns the numeric value of an ASCII hex digit, or `None` otherwise.
pub fn hex_digit_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

/// Returns `true` if `host` names the testnet host and nothing else.
///
/// DNS names are case-insensitive, so the comparison ignores ASCII case.
/// Anything extra — a port, userinfo, a trailing dot, surrounding
/// whitespace, or the testnet name as a subdomain of another domain —
/// makes this return `false`. Note that [`is_testnet_url`] is stricter
/// still: a canonical URL must spell the host in lowercase.
pub fn is_testnet_host(host: &str) -> bool {
    host.eq_ignore_ascii_case(TESTNET_HOST)
}

/// Returns `true` if `key` is a valid query parameter key.
///
/// Keys must be non-empty and consist only of ASCII alphanumerics, `-`,
/// `_`, and `.`, so a key can never contain a separator such as `&` or `=`.
pub fn is_valid_param_key(key: &str) -> bool {
    !key.is_empty()
        && key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

/// Validates a request path against the canonical path invariants.
///
/// A valid path starts with `/`, contains no `//`, no `.` or `..`
/// segment, no `?` or `#`, and only unreserved characters plus `/` as
/// separators. Percent signs are rejected, so an encoded traversal such
/// as `%2e%2e` cannot slip past the dot-segment check.
///
/// # Errors
///
/// Returns the specific [`UrlError`] describing the first violated rule.
pub fn validate_path(path: &str) -> Result<(), UrlError> {
    if path.is_empty() {
        return Err(UrlError::EmptyPath);
    }
    if path.len() > MAX_PATH_LEN {
        return Err(UrlError::PathTooLong);
    }
    if !path.starts_with('/') {
        return Err(UrlError::MissingLeadingSlash);
    }
    if path.contains("//") {
        return Err(UrlError::DoubleSlash);
    }
    if path.contains('#') {
        return Err(UrlError::FragmentNotAllowed);
    }
    if path.contains('?') {
        return Err(UrlError::QueryInPath);
    }
    for segment in path.split('/') {
        if segment == "." || segment == ".." {
            return Err(UrlError::DotSegment);
        }
    }
    for ch in path.chars() {
        if !(ch.is_ascii_alphanumeric() || matches!(ch, '/' | '-' | '_' | '.' | '~')) {
            return Err(UrlError::InvalidPathChar(ch));
        }
    }
    Ok(())
}

/// Validates one query value: unreserved bytes and `%XX` escapes only.
///
/// An escape must be two hex digits decoding to a non-control byte, which
/// is exactly what [`percent_encode_component`] can produce. A raw `+` is
/// rejected because its meaning (space versus literal plus) is ambiguous.
pub fn validate_query_value(value: &str) -> Result<(), UrlError> {
    let bytes = value.as_bytes();
    let mut index = 0_usize;
    while index < bytes.len() {
        let byte = bytes[index];
        if byte == b'%' {
            let high = bytes
                .get(index + 1)
                .copied()
                .and_then(hex_digit_value)
                .ok_or(UrlError::InvalidQuery)?;
            let low = bytes
                .get(index + 2)
                .copied()
                .and_then(hex_digit_value)
                .ok_or(UrlError::InvalidQuery)?;
            let decoded = high
                .checked_mul(16)
                .and_then(|shifted| shifted.checked_add(low))
                .ok_or(UrlError::InvalidQuery)?;
            if decoded < 0x20 || decoded == 0x7f {
                return Err(UrlError::InvalidQuery);
            }
            index += 3;
        } else if is_unreserved_byte(byte) {
            index += 1;
        } else {
            return Err(UrlError::InvalidQuery);
        }
    }
    Ok(())
}

/// Validates a raw query string against the canonical query invariants.
///
/// A valid query is one or more `key=value` pairs joined by single `&`
/// separators, with valid keys (see [`is_valid_param_key`]) and values
/// accepted by [`validate_query_value`]. Values may be empty; keys may
/// not. Prefer [`build_with_params`] over hand-writing a query string.
///
/// # Errors
///
/// Returns the specific [`UrlError`] describing the first violated rule.
pub fn validate_query(query: &str) -> Result<(), UrlError> {
    if query.is_empty() {
        return Err(UrlError::EmptyQuery);
    }
    if query.len() > MAX_QUERY_LEN {
        return Err(UrlError::QueryTooLong);
    }
    if query.contains('#') {
        return Err(UrlError::FragmentNotAllowed);
    }
    for pair in query.split('&') {
        let Some((key, value)) = pair.split_once('=') else {
            return Err(UrlError::InvalidQuery);
        };
        if !is_valid_param_key(key) || value.contains('=') {
            return Err(UrlError::InvalidQuery);
        }
        validate_query_value(value)?;
    }
    Ok(())
}

/// Percent-encodes one query component, byte by byte over its UTF-8 form.
///
/// Unreserved bytes pass through unchanged; every other byte becomes an
/// uppercase `%XX` escape. In particular `&`, `=`, `?`, `#`, `/`, and
/// space are encoded, so an encoded value is always exactly one value.
pub fn percent_encode_component(input: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut encoded = String::with_capacity(input.len());
    for byte in input.bytes() {
        if is_unreserved_byte(byte) {
            encoded.push(char::from(byte));
        } else {
            encoded.push('%');
            encoded.push(char::from(HEX[usize::from(byte >> 4)]));
            encoded.push(char::from(HEX[usize::from(byte & 0x0f)]));
        }
    }
    encoded
}

/// Builds a canonical testnet URL from a path and an optional raw query.
///
/// The result always starts with [`TESTNET_BASE_URL`], followed by the
/// validated path, followed by `?` and the validated query when one is
/// supplied. There is no way to influence the scheme or host.
///
/// # Errors
///
/// Returns an error if the path or query violates its invariants, or if
/// the complete URL would exceed [`MAX_URL_LEN`] bytes.
pub fn build_testnet_url(path: &str, query: Option<&str>) -> Result<String, UrlError> {
    validate_path(path)?;
    if let Some(query) = query {
        validate_query(query)?;
    }
    let mut capacity = TESTNET_BASE_URL
        .len()
        .checked_add(path.len())
        .ok_or(UrlError::UrlTooLong)?;
    if let Some(query) = query {
        capacity = capacity
            .checked_add(1)
            .and_then(|total| total.checked_add(query.len()))
            .ok_or(UrlError::UrlTooLong)?;
    }
    if capacity > MAX_URL_LEN {
        return Err(UrlError::UrlTooLong);
    }
    let mut url = String::with_capacity(capacity);
    url.push_str(TESTNET_BASE_URL);
    url.push_str(path);
    if let Some(query) = query {
        url.push('?');
        url.push_str(query);
    }
    debug_assert!(is_testnet_url(&url));
    Ok(url)
}

/// Builds a canonical testnet URL from a path and ordered parameters.
///
/// Parameter order and duplicate keys are preserved. Keys must satisfy
/// [`is_valid_param_key`]; values may contain any non-control text and
/// are percent-encoded, so a value cannot inject separators or a
/// fragment. An empty parameter list produces no `?` at all.
///
/// # Errors
///
/// Returns an error if the path is invalid, a key or value is invalid,
/// there are too many parameters, or a length limit would be exceeded.
pub fn build_with_params(path: &str, params: &[(&str, &str)]) -> Result<String, UrlError> {
    validate_path(path)?;
    if params.len() > MAX_PARAM_COUNT {
        return Err(UrlError::TooManyParams);
    }
    if params.is_empty() {
        return build_testnet_url(path, None);
    }
    let mut query = String::new();
    for (index, (key, value)) in params.iter().enumerate() {
        if !is_valid_param_key(key) {
            return Err(UrlError::InvalidParamKey);
        }
        if value.chars().any(char::is_control) {
            return Err(UrlError::InvalidParamValue);
        }
        if index > 0 {
            query.push('&');
        }
        query.push_str(key);
        query.push('=');
        query.push_str(&percent_encode_component(value));
        if query.len() > MAX_QUERY_LEN {
            return Err(UrlError::QueryTooLong);
        }
    }
    build_testnet_url(path, Some(&query))
}

/// Extracts the authority of an `https` URL, rejecting decorated forms.
///
/// Returns `None` for non-`https` input, an empty authority, or an
/// authority containing userinfo (`@`), a port (`:`), a query or fragment
/// marker, or a backslash. This is a parsing helper for validation; it
/// does not by itself prove the host is the testnet host.
pub fn host_of(url: &str) -> Option<&str> {
    let rest = url.strip_prefix("https://")?;
    let end = rest.find('/').unwrap_or(rest.len());
    let authority = &rest[..end];
    if authority.is_empty()
        || authority
            .chars()
            .any(|ch| matches!(ch, '@' | ':' | '?' | '#' | '\\') || ch.is_whitespace())
    {
        return None;
    }
    Some(authority)
}

/// Returns `true` only for a canonical testnet URL.
///
/// Canonical means: exactly [`TESTNET_BASE_URL`], optionally followed by a
/// valid path and a valid query, within [`MAX_URL_LEN`] bytes. The bare
/// base URL counts as valid. Look-alike hosts fail because the character
/// after the base must be `/` (or the end of the string), so a host that
/// merely starts with the testnet name is rejected, as are other schemes,
/// userinfo, ports, uppercase hosts, and fragments.
pub fn is_testnet_url(url: &str) -> bool {
    if url.len() > MAX_URL_LEN {
        return false;
    }
    let Some(rest) = url.strip_prefix(TESTNET_BASE_URL) else {
        return false;
    };
    if rest.is_empty() {
        return true;
    }
    if !rest.starts_with('/') {
        return false;
    }
    match rest.split_once('?') {
        Some((path, query)) => validate_path(path).is_ok() && validate_query(query).is_ok(),
        None => validate_path(rest).is_ok(),
    }
}

/// Checks that `url` is a canonical testnet URL, for use before sending.
///
/// # Errors
///
/// Returns [`UrlError::NotTestnetUrl`] if [`is_testnet_url`] is `false`.
pub fn ensure_testnet_url(url: &str) -> Result<(), UrlError> {
    if is_testnet_url(url) {
        Ok(())
    } else {
        Err(UrlError::NotTestnetUrl)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_canonical_url_without_query() {
        let url = build_testnet_url("/api/v3/ping", None).expect("valid path");
        assert_eq!(url, "https://testnet.binance.vision/api/v3/ping");
        assert!(is_testnet_url(&url));
        assert_eq!(host_of(&url), Some(TESTNET_HOST));
        assert_eq!(ensure_testnet_url(&url), Ok(()));
    }

    #[test]
    fn builds_canonical_url_with_raw_query() {
        let url = build_testnet_url("/api/v3/ticker/price", Some("symbol=BTCUSDT"))
            .expect("valid path and query");
        assert_eq!(
            url,
            "https://testnet.binance.vision/api/v3/ticker/price?symbol=BTCUSDT"
        );
        assert!(is_testnet_url(&url));
    }

    #[test]
    fn params_are_encoded_and_cannot_inject_separators() {
        let url = build_with_params(
            "/api/v3/order/test",
            &[("symbol", "BTC USDT"), ("note", "a&b=c#d/e?f")],
        )
        .expect("encodable params");
        assert_eq!(
            url,
            "https://testnet.binance.vision/api/v3/order/test\
             ?symbol=BTC%20USDT&note=a%26b%3Dc%23d%2Fe%3Ff"
        );
        assert!(is_testnet_url(&url));
        assert_eq!(url.matches('&').count(), 1);
        assert!(!url.contains('#'));
    }

    #[test]
    fn empty_params_produce_no_question_mark() {
        let url = build_with_params("/api/v3/time", &[]).expect("valid path");
        assert_eq!(url, "https://testnet.binance.vision/api/v3/time");
        assert!(!url.contains('?'));
    }

    #[test]
    fn rejects_every_non_testnet_or_decorated_url() {
        let rejected = [
            "https://example.com/api/v3/ping",
            "http://testnet.binance.vision/api/v3/ping",
            "https://testnet.binance.vision.evil.example/api/v3/ping",
            "https://evil.example/testnet.binance.vision/api/v3/ping",
            "https://user@testnet.binance.vision/api/v3/ping",
            "https://testnet.binance.vision:443/api/v3/ping",
            "https://testnet.binance.vision./api/v3/ping",
            "https://TESTNET.BINANCE.VISION/api/v3/ping",
            "//testnet.binance.vision/api/v3/ping",
            "testnet.binance.vision/api/v3/ping",
            "https://testnet.binance.vision/api/v3/ping#fragment",
            "https://testnet.binance.vision/api/v3/ping?",
            "https://testnet.binance.vision?symbol=BTCUSDT",
            "https://testnet.binance.vision\\api\\v3\\ping",
            "",
            "h",
            "https://",
        ];
        for url in rejected {
            assert!(!is_testnet_url(url), "must reject {url:?}");
            assert_eq!(ensure_testnet_url(url), Err(UrlError::NotTestnetUrl));
        }
    }

    #[test]
    fn host_check_is_exact_apart_from_case() {
        assert!(is_testnet_host("testnet.binance.vision"));
        assert!(is_testnet_host("TESTNET.BINANCE.VISION"));
        for host in [
            "",
            "testnet.binance.vision.",
            "testnet.binance.vision:443",
            "user@testnet.binance.vision",
            "x.testnet.binance.vision",
            "testnet.binance.vision.evil.example",
            " testnet.binance.vision",
            "testnet.binance.vision ",
        ] {
            assert!(!is_testnet_host(host), "must reject host {host:?}");
        }
    }

    #[test]
    fn rejects_path_injection_and_traversal() {
        let rejected = [
            "",
            "api/v3/ping",
            "//evil.example/api/v3/ping",
            "/api//v3/ping",
            "/api/../secret",
            "/api/./ping",
            "/..",
            "/api/%2e%2e/secret",
            "/api/v3/ping?symbol=BTCUSDT",
            "/api/v3/ping#fragment",
            "/api\\v3\\ping",
            "/api/v3/ping ",
            "/api/@evil.example/ping",
            "/api/v3/ping\n",
        ];
        for path in rejected {
            assert!(validate_path(path).is_err(), "must reject path {path:?}");
            assert!(build_testnet_url(path, None).is_err());
            assert!(build_with_params(path, &[("a", "1")]).is_err());
        }
        assert_eq!(validate_path(""), Err(UrlError::EmptyPath));
        assert_eq!(validate_path("api"), Err(UrlError::MissingLeadingSlash));
        assert_eq!(validate_path("/a/../b"), Err(UrlError::DotSegment));
        assert_eq!(validate_path("/a//b"), Err(UrlError::DoubleSlash));
    }

    #[test]
    fn rejects_non_canonical_queries() {
        let rejected = [
            "",
            "symbol",
            "=BTCUSDT",
            "symbol=BTCUSDT&",
            "&symbol=BTCUSDT",
            "a=1&&b=2",
            "symbol=BTC USDT",
            "symbol=BTC+USDT",
            "a=1#b=2",
            "a=1?b=2",
            "a=b=c",
            "a=%2",
            "a=%zz",
            "a=%00",
            "a b=1",
        ];
        for query in rejected {
            assert!(validate_query(query).is_err(), "must reject {query:?}");
            assert!(build_testnet_url("/api/v3/ping", Some(query)).is_err());
        }
        assert!(validate_query("symbol=BTCUSDT&limit=10").is_ok());
        assert!(validate_query("note=a%26b%3Dc").is_ok());
        assert!(validate_query("empty=").is_ok());
    }

    #[test]
    fn rejects_bad_param_keys_values_and_counts() {
        assert_eq!(
            build_with_params("/api/v3/ping", &[("", "1")]),
            Err(UrlError::InvalidParamKey)
        );
        assert_eq!(
            build_with_params("/api/v3/ping", &[("a&b", "1")]),
            Err(UrlError::InvalidParamKey)
        );
        assert_eq!(
            build_with_params("/api/v3/ping", &[("a", "line\nbreak")]),
            Err(UrlError::InvalidParamValue)
        );
        let many: Vec<(&str, &str)> = (0..=MAX_PARAM_COUNT).map(|_| ("k", "v")).collect();
        assert_eq!(
            build_with_params("/api/v3/ping", &many),
            Err(UrlError::TooManyParams)
        );
    }

    #[test]
    fn length_limits_are_enforced_without_panicking() {
        let long_path = format!("/{}", "a".repeat(MAX_PATH_LEN));
        assert_eq!(validate_path(&long_path), Err(UrlError::PathTooLong));
        let long_query = format!("k={}", "v".repeat(MAX_QUERY_LEN));
        assert_eq!(validate_query(&long_query), Err(UrlError::QueryTooLong));
        let long_value = "v".repeat(MAX_QUERY_LEN);
        assert_eq!(
            build_with_params("/api/v3/ping", &[("k", long_value.as_str())]),
            Err(UrlError::QueryTooLong)
        );
        assert!(!is_testnet_url(&"x".repeat(MAX_URL_LEN + 1)));
    }

    #[test]
    fn percent_encoding_keeps_unreserved_and_escapes_the_rest() {
        assert_eq!(percent_encode_component(""), "");
        assert_eq!(percent_encode_component("Az09-_.~"), "Az09-_.~");
        assert_eq!(percent_encode_component(" &="), "%20%26%3D");
        assert_eq!(percent_encode_component("é"), "%C3%A9");
        assert_eq!(hex_digit_value(b'F'), Some(15));
        assert_eq!(hex_digit_value(b'g'), None);
    }

    #[test]
    fn short_and_empty_inputs_never_panic() {
        for input in ["", "/", "?", "#", "%", "https://", "https://a"] {
            let _ = is_testnet_url(input);
            let _ = host_of(input);
            let _ = validate_path(input);
            let _ = validate_query(input);
            let _ = percent_encode_component(input);
        }
        assert_eq!(host_of(""), None);
        assert_eq!(host_of("https://"), None);
        assert!(is_testnet_url(TESTNET_BASE_URL));
        assert!(is_testnet_url("https://testnet.binance.vision/"));
    }

    #[test]
    fn generated_urls_always_satisfy_the_invariants() {
        // Deterministic pseudo-random paths and values: whatever the
        // builder accepts must be a canonical testnet URL, and whatever
        // it rejects must produce no URL at all.
        let mut state: u64 = 0x9e37_79b9_7f4a_7c15;
        let mut next = move || {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (state >> 33) as usize
        };
        let segment_chars: &[u8] = b"abcdefghijklmnopqrstuvwxyz0123456789-_";
        let value_chars: &[u8] = b"abcXYZ019 & =#/?+%@~";
        for _ in 0..512 {
            let segment_count = 1 + next() % 4;
            let mut path = String::new();
            for _ in 0..segment_count {
                path.push('/');
                let segment_len = 1 + next() % 12;
                for _ in 0..segment_len {
                    let ch = segment_chars[next() % segment_chars.len()];
                    path.push(char::from(ch));
                }
            }
            let value_len = next() % 20;
            let mut value = String::new();
            for _ in 0..value_len {
                let ch = value_chars[next() % value_chars.len()];
                value.push(char::from(ch));
            }
            let url = build_with_params(&path, &[("k", value.as_str())])
                .expect("generated path and value are valid");
            assert!(url.starts_with(TESTNET_BASE_URL), "bad base in {url}");
            assert_eq!(host_of(&url), Some(TESTNET_HOST));
            assert!(is_testnet_url(&url), "builder output rejected: {url}");
            assert!(!url.contains('#'));
            assert!(!url[TESTNET_BASE_URL.len()..].contains("//"));
        }
    }
}
