//! Host guard for Binance Spot testnet URLs.
//!
//! This module is pure logic: it performs no network or file I/O, holds no
//! credentials, and never echoes the rejected input back in an error (the
//! input may contain userinfo that must not reach a log line).
//!
//! The only accepted authority is exactly `testnet.binance.vision` over
//! `https`. In particular this rejects, rather than trying to repair:
//!
//! - userinfo tricks such as `https://testnet.binance.vision@evil.example/`
//!   and also userinfo in front of the real testnet host;
//! - any port, including the default `:443`, an empty port, or a port with
//!   leading zeroes;
//! - subdomains, suffix domains, prefix lookalikes, a trailing root dot,
//!   bracketed IP literals, and percent-encoded host text;
//! - scheme-relative URLs, non-`https` schemes, backslashes, whitespace,
//!   control characters, non-ASCII (homograph) text, and fragments.
//!
//! Scheme and host letter case is accepted because both are
//! case-insensitive in a URL, but the validated value is always normalised
//! to the canonical lowercase origin, so downstream code never has to
//! re-check what it was handed.

use std::fmt;

/// The one and only accepted host: Binance Spot testnet.
pub const TESTNET_HOST: &str = "testnet.binance.vision";

/// The canonical origin for the testnet host.
pub const TESTNET_HTTPS_ORIGIN: &str = "https://testnet.binance.vision";

/// Path of the public klines endpoint used by Step 3.
pub const KLINES_PATH: &str = "/api/v3/klines";

/// Maximum accepted URL length in bytes.
pub const MAX_URL_LEN: usize = 2048;

/// Maximum accepted host length in bytes.
pub const MAX_HOST_LEN: usize = 253;

/// Why a URL, origin, or host was refused by the guard.
///
/// No variant carries any part of the rejected input, so an error value is
/// always safe to log even when the input contained userinfo.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HostGuardError {
    /// The input was empty.
    Empty,
    /// The input exceeded the accepted length limit.
    TooLong {
        /// Length of the rejected input in bytes.
        len: usize,
        /// Limit that was exceeded, in bytes.
        max: usize,
    },
    /// No `scheme://` prefix was present (includes scheme-relative URLs).
    MissingScheme,
    /// A scheme other than `https` was present.
    UnsupportedScheme,
    /// `https` was present but not followed by exactly `://`.
    MalformedScheme,
    /// Nothing appeared between `https://` and the path or query.
    MissingAuthority,
    /// An `@` appeared in the authority, i.e. userinfo was present.
    UserinfoPresent,
    /// A `:` appeared in the authority, i.e. a port was present.
    PortPresent,
    /// A bracketed literal host such as an IPv6 address was present.
    BracketedHost,
    /// A `%` appeared in the authority, i.e. the host was encoded.
    PercentEncodedHost,
    /// The host ended in a root dot, so it was not an exact match.
    TrailingDotHost,
    /// The host contained a character that cannot appear in a host name.
    InvalidHostCharacter,
    /// The host was well-formed but was not exactly the testnet host.
    HostMismatch,
    /// Whitespace or a control character appeared in the URL.
    WhitespaceOrControl,
    /// Non-ASCII text appeared in the URL.
    NonAscii,
    /// A backslash appeared in the URL.
    BackslashPresent,
    /// A `#` fragment appeared in the URL.
    FragmentPresent,
    /// A character that cannot appear unescaped in a URL was present.
    InvalidCharacter,
    /// A `%` in the path or query was not followed by two hex digits.
    InvalidPercentEscape,
    /// A `?` was present with an empty query after it.
    EmptyQuery,
    /// The path contained an empty segment (`//`).
    EmptyPathSegment,
    /// The path contained a `.` or `..` segment.
    DotPathSegment,
    /// An origin was expected but a non-root path was present.
    OriginHasPath,
    /// An origin was expected but a query was present.
    OriginHasQuery,
}

impl HostGuardError {
    /// Stable machine-readable code for this rejection reason.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Empty => "empty",
            Self::TooLong { .. } => "too_long",
            Self::MissingScheme => "missing_scheme",
            Self::UnsupportedScheme => "unsupported_scheme",
            Self::MalformedScheme => "malformed_scheme",
            Self::MissingAuthority => "missing_authority",
            Self::UserinfoPresent => "userinfo_present",
            Self::PortPresent => "port_present",
            Self::BracketedHost => "bracketed_host",
            Self::PercentEncodedHost => "percent_encoded_host",
            Self::TrailingDotHost => "trailing_dot_host",
            Self::InvalidHostCharacter => "invalid_host_character",
            Self::HostMismatch => "host_mismatch",
            Self::WhitespaceOrControl => "whitespace_or_control",
            Self::NonAscii => "non_ascii",
            Self::BackslashPresent => "backslash_present",
            Self::FragmentPresent => "fragment_present",
            Self::InvalidCharacter => "invalid_character",
            Self::InvalidPercentEscape => "invalid_percent_escape",
            Self::EmptyQuery => "empty_query",
            Self::EmptyPathSegment => "empty_path_segment",
            Self::DotPathSegment => "dot_path_segment",
            Self::OriginHasPath => "origin_has_path",
            Self::OriginHasQuery => "origin_has_query",
        }
    }
}

impl fmt::Display for HostGuardError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => write!(f, "url is empty"),
            Self::TooLong { len, max } => {
                write!(f, "input of {len} bytes exceeds the {max} byte limit")
            }
            Self::MissingScheme => write!(f, "url has no scheme"),
            Self::UnsupportedScheme => write!(f, "only the https scheme is allowed"),
            Self::MalformedScheme => write!(f, "https scheme is not followed by ://"),
            Self::MissingAuthority => write!(f, "url has no host"),
            Self::UserinfoPresent => write!(f, "userinfo is not allowed in the url"),
            Self::PortPresent => write!(f, "an explicit port is not allowed in the url"),
            Self::BracketedHost => write!(f, "bracketed literal hosts are not allowed"),
            Self::PercentEncodedHost => write!(f, "percent-encoded hosts are not allowed"),
            Self::TrailingDotHost => write!(f, "host must not end in a dot"),
            Self::InvalidHostCharacter => write!(f, "host contains an invalid character"),
            Self::HostMismatch => write!(f, "host is not exactly {TESTNET_HOST}"),
            Self::WhitespaceOrControl => {
                write!(f, "url contains whitespace or a control character")
            }
            Self::NonAscii => write!(f, "url contains non-ascii text"),
            Self::BackslashPresent => write!(f, "url contains a backslash"),
            Self::FragmentPresent => write!(f, "url fragments are not allowed"),
            Self::InvalidCharacter => write!(f, "url contains an invalid character"),
            Self::InvalidPercentEscape => write!(f, "url contains a bad percent escape"),
            Self::EmptyQuery => write!(f, "url query is empty"),
            Self::EmptyPathSegment => write!(f, "url path contains an empty segment"),
            Self::DotPathSegment => write!(f, "url path contains a dot segment"),
            Self::OriginHasPath => write!(f, "origin must not carry a path"),
            Self::OriginHasQuery => write!(f, "origin must not carry a query"),
        }
    }
}

impl std::error::Error for HostGuardError {}

/// A URL that passed the guard.
///
/// The fields are private so the only way to obtain one is through
/// [`validate_testnet_url`]; a value of this type is therefore proof that
/// the host was exactly the testnet host with no userinfo and no port.
/// The stored text is normalised: lowercase `https` scheme and host, and
/// a `/` path when the input carried no path.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ValidatedTestnetUrl {
    normalized: String,
    path: String,
    query: Option<String>,
}

impl ValidatedTestnetUrl {
    /// The full normalised URL, safe to hand to an HTTP client.
    pub fn as_str(&self) -> &str {
        &self.normalized
    }

    /// Consume the value and return the normalised URL text.
    pub fn into_string(self) -> String {
        self.normalized
    }

    /// The scheme, always `https`.
    pub fn scheme(&self) -> &'static str {
        "https"
    }

    /// The host, always exactly the testnet host.
    pub fn host(&self) -> &'static str {
        TESTNET_HOST
    }

    /// The canonical origin, with no trailing slash.
    pub fn origin(&self) -> &'static str {
        TESTNET_HTTPS_ORIGIN
    }

    /// The path, always starting with `/`.
    pub fn path(&self) -> &str {
        &self.path
    }

    /// The query text without the leading `?`, if one was present.
    pub fn query(&self) -> Option<&str> {
        self.query.as_deref()
    }

    /// Whether the URL carried a query string.
    pub fn has_query(&self) -> bool {
        self.query.is_some()
    }

    /// Whether this URL targets the public klines endpoint.
    pub fn is_klines_endpoint(&self) -> bool {
        self.path == KLINES_PATH
    }
}

impl fmt::Display for ValidatedTestnetUrl {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.normalized)
    }
}

/// Validate a bare authority (the part between `https://` and the path).
///
/// Accepts only exactly [`TESTNET_HOST`], case-insensitively. Any
/// userinfo, port, bracket, percent sign, trailing dot, or other host is
/// refused with a specific reason.
pub fn validate_authority(authority: &str) -> Result<(), HostGuardError> {
    if authority.is_empty() {
        return Err(HostGuardError::MissingAuthority);
    }
    if authority.len() > MAX_HOST_LEN {
        return Err(HostGuardError::TooLong {
            len: authority.len(),
            max: MAX_HOST_LEN,
        });
    }
    // Order matters for a precise reason: userinfo first, because in
    // `testnet.binance.vision@evil.example` the testnet text is only the
    // userinfo and the real host is what follows the `@`.
    if authority.contains('@') {
        return Err(HostGuardError::UserinfoPresent);
    }
    if authority.contains('[') || authority.contains(']') {
        return Err(HostGuardError::BracketedHost);
    }
    if authority.contains(':') {
        return Err(HostGuardError::PortPresent);
    }
    if authority.contains('%') {
        return Err(HostGuardError::PercentEncodedHost);
    }
    if authority.ends_with('.') {
        return Err(HostGuardError::TrailingDotHost);
    }
    let has_invalid = authority
        .chars()
        .any(|c| !(c.is_ascii_alphanumeric() || c == '-' || c == '.'));
    if has_invalid {
        return Err(HostGuardError::InvalidHostCharacter);
    }
    if !authority.eq_ignore_ascii_case(TESTNET_HOST) {
        return Err(HostGuardError::HostMismatch);
    }
    Ok(())
}

/// Validate a bare host name with no scheme, path, userinfo, or port.
pub fn validate_testnet_host(host: &str) -> Result<(), HostGuardError> {
    if host.is_empty() {
        return Err(HostGuardError::Empty);
    }
    validate_authority(host)
}

/// Whether a bare host name is exactly the testnet host.
pub fn is_testnet_host(host: &str) -> bool {
    validate_testnet_host(host).is_ok()
}

/// Whether every `%` in `text` is followed by two hexadecimal digits.
pub fn has_valid_percent_escapes(text: &str) -> bool {
    let bytes = text.as_bytes();
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' {
            let first = bytes.get(index + 1).copied();
            let second = bytes.get(index + 2).copied();
            match (first, second) {
                (Some(a), Some(b)) if a.is_ascii_hexdigit() && b.is_ascii_hexdigit() => {
                    index += 3;
                }
                _ => return false,
            }
        } else {
            index += 1;
        }
    }
    true
}

/// Validate a path: it must start with `/` and carry no empty or dot
/// segments. The root path `/` itself is accepted.
pub fn validate_path(path: &str) -> Result<(), HostGuardError> {
    if path == "/" {
        return Ok(());
    }
    if !path.starts_with('/') {
        return Err(HostGuardError::InvalidCharacter);
    }
    for segment in path[1..].split('/') {
        if segment.is_empty() {
            return Err(HostGuardError::EmptyPathSegment);
        }
        if segment == "." || segment == ".." {
            return Err(HostGuardError::DotPathSegment);
        }
    }
    Ok(())
}

/// Validate a full URL and return its normalised form.
///
/// Only `https` URLs whose authority is exactly the testnet host, with no
/// userinfo and no port, are accepted. See the module documentation for
/// the full list of refused tricks.
pub fn validate_testnet_url(url: &str) -> Result<ValidatedTestnetUrl, HostGuardError> {
    if url.is_empty() {
        return Err(HostGuardError::Empty);
    }
    if url.len() > MAX_URL_LEN {
        return Err(HostGuardError::TooLong {
            len: url.len(),
            max: MAX_URL_LEN,
        });
    }
    for c in url.chars() {
        if c.is_ascii_control() || c == ' ' {
            return Err(HostGuardError::WhitespaceOrControl);
        }
        if !c.is_ascii() {
            return Err(HostGuardError::NonAscii);
        }
        if c == '\\' {
            return Err(HostGuardError::BackslashPresent);
        }
        if c == '#' {
            return Err(HostGuardError::FragmentPresent);
        }
        if matches!(c, '"' | '<' | '>' | '^' | '`' | '{' | '|' | '}') {
            return Err(HostGuardError::InvalidCharacter);
        }
    }

    // The input is pure ASCII at this point, so byte slicing on the
    // scheme prefix cannot split a multi-byte character.
    let has_https_prefix = url
        .get(..8)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("https://"));
    if !has_https_prefix {
        let starts_https = url
            .get(..6)
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case("https:"));
        if starts_https {
            return Err(HostGuardError::MalformedScheme);
        }
        if url.contains("://") {
            return Err(HostGuardError::UnsupportedScheme);
        }
        return Err(HostGuardError::MissingScheme);
    }

    let rest = &url[8..];
    let authority_end = rest.find(['/', '?']).unwrap_or(rest.len());
    let authority = &rest[..authority_end];
    let remainder = &rest[authority_end..];
    validate_authority(authority)?;

    if !has_valid_percent_escapes(remainder) {
        return Err(HostGuardError::InvalidPercentEscape);
    }

    let (path, query) = if remainder.is_empty() {
        ("/".to_string(), None)
    } else if let Some(query_text) = remainder.strip_prefix('?') {
        if query_text.is_empty() {
            return Err(HostGuardError::EmptyQuery);
        }
        ("/".to_string(), Some(query_text.to_string()))
    } else {
        match remainder.split_once('?') {
            Some((path_text, query_text)) => {
                if query_text.is_empty() {
                    return Err(HostGuardError::EmptyQuery);
                }
                (path_text.to_string(), Some(query_text.to_string()))
            }
            None => (remainder.to_string(), None),
        }
    };
    validate_path(&path)?;

    let normalized = match &query {
        Some(query_text) => format!("{TESTNET_HTTPS_ORIGIN}{path}?{query_text}"),
        None => format!("{TESTNET_HTTPS_ORIGIN}{path}"),
    };
    Ok(ValidatedTestnetUrl {
        normalized,
        path,
        query,
    })
}

/// Whether a full URL passes the guard.
pub fn is_testnet_url(url: &str) -> bool {
    validate_testnet_url(url).is_ok()
}

/// Validate a bare origin: `https://testnet.binance.vision` with an
/// optional single trailing slash and nothing else.
///
/// On success returns the canonical origin text.
pub fn validate_testnet_origin(origin: &str) -> Result<&'static str, HostGuardError> {
    let validated = validate_testnet_url(origin)?;
    if validated.path() != "/" {
        return Err(HostGuardError::OriginHasPath);
    }
    if validated.has_query() {
        return Err(HostGuardError::OriginHasQuery);
    }
    Ok(TESTNET_HTTPS_ORIGIN)
}

/// Whether a bare origin passes the guard.
pub fn is_testnet_origin(origin: &str) -> bool {
    validate_testnet_origin(origin).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_exact_testnet_klines_url() {
        let url = "https://testnet.binance.vision/api/v3/klines?symbol=BTCUSDT&interval=15m";
        let validated = validate_testnet_url(url).expect("exact testnet url must pass");
        assert_eq!(validated.as_str(), url);
        assert_eq!(validated.scheme(), "https");
        assert_eq!(validated.host(), TESTNET_HOST);
        assert_eq!(validated.origin(), TESTNET_HTTPS_ORIGIN);
        assert_eq!(validated.path(), KLINES_PATH);
        assert_eq!(validated.query(), Some("symbol=BTCUSDT&interval=15m"));
        assert!(validated.has_query());
        assert!(validated.is_klines_endpoint());
        assert!(is_testnet_url(url));
    }

    #[test]
    fn normalises_case_and_missing_path() {
        let validated =
            validate_testnet_url("HTTPS://TESTNET.BINANCE.VISION").expect("case must pass");
        assert_eq!(validated.as_str(), "https://testnet.binance.vision/");
        assert_eq!(validated.path(), "/");
        assert_eq!(validated.query(), None);
        assert!(!validated.has_query());
        assert!(!validated.is_klines_endpoint());
        assert_eq!(
            validated.into_string(),
            "https://testnet.binance.vision/".to_string()
        );
    }

    #[test]
    fn normalises_query_only_url() {
        let validated = validate_testnet_url("https://testnet.binance.vision?x=1")
            .expect("query-only url must pass");
        assert_eq!(validated.as_str(), "https://testnet.binance.vision/?x=1");
        assert_eq!(validated.query(), Some("x=1"));
    }

    #[test]
    fn rejects_userinfo_tricks() {
        // The testnet text is only userinfo here; the real host follows @.
        assert_eq!(
            validate_testnet_url("https://testnet.binance.vision@evil.example/"),
            Err(HostGuardError::UserinfoPresent)
        );
        // Userinfo in front of the real host is refused too.
        assert_eq!(
            validate_testnet_url("https://user:pass@testnet.binance.vision/"),
            Err(HostGuardError::UserinfoPresent)
        );
        assert_eq!(
            validate_testnet_url("https://@testnet.binance.vision/"),
            Err(HostGuardError::UserinfoPresent)
        );
        assert_eq!(
            validate_testnet_url("https://testnet.binance.vision%40evil.example/"),
            Err(HostGuardError::PercentEncodedHost)
        );
        assert!(!is_testnet_url("https://a@b@testnet.binance.vision/"));
    }

    #[test]
    fn rejects_every_port_form() {
        for url in [
            "https://testnet.binance.vision:443/api/v3/klines",
            "https://testnet.binance.vision:8443/",
            "https://testnet.binance.vision:0443/",
            "https://testnet.binance.vision:/",
            "https://testnet.binance.vision:443@evil.example/",
        ] {
            let result = validate_testnet_url(url);
            assert!(result.is_err(), "port form must be refused: {url}");
        }
        assert_eq!(
            validate_testnet_url("https://testnet.binance.vision:443/"),
            Err(HostGuardError::PortPresent)
        );
        assert_eq!(
            validate_testnet_url("https://testnet.binance.vision:/"),
            Err(HostGuardError::PortPresent)
        );
    }

    #[test]
    fn rejects_lookalike_hosts() {
        for url in [
            "https://sub.testnet.binance.vision/",
            "https://testnet.binance.vision.evil.example/",
            "https://eviltestnet.binance.vision/",
            "https://testnet-binance-vision.example/",
            "https://testnet.binance.vision./",
            "https://127.0.0.1/",
            "https://[::1]/",
            "https://testnet_b.inance.vision/",
            "https://xn--testnet-9ua.example/",
            "https://evil.example/",
        ] {
            assert!(!is_testnet_url(url), "lookalike must be refused: {url}");
        }
        assert_eq!(
            validate_testnet_url("https://testnet.binance.vision./"),
            Err(HostGuardError::TrailingDotHost)
        );
        assert_eq!(
            validate_testnet_url("https://[::1]/"),
            Err(HostGuardError::BracketedHost)
        );
        assert_eq!(
            validate_testnet_url("https://evil.example/"),
            Err(HostGuardError::HostMismatch)
        );
    }

    #[test]
    fn rejects_scheme_tricks() {
        assert_eq!(
            validate_testnet_url("http://testnet.binance.vision/"),
            Err(HostGuardError::UnsupportedScheme)
        );
        assert_eq!(
            validate_testnet_url("ws://testnet.binance.vision/"),
            Err(HostGuardError::UnsupportedScheme)
        );
        assert_eq!(
            validate_testnet_url("//testnet.binance.vision/"),
            Err(HostGuardError::MissingScheme)
        );
        assert_eq!(
            validate_testnet_url("testnet.binance.vision/api/v3/klines"),
            Err(HostGuardError::MissingScheme)
        );
        assert_eq!(
            validate_testnet_url("https:testnet.binance.vision/"),
            Err(HostGuardError::MalformedScheme)
        );
        assert_eq!(
            validate_testnet_url("https:/testnet.binance.vision/"),
            Err(HostGuardError::MalformedScheme)
        );
        assert_eq!(
            validate_testnet_url("https:\\\\testnet.binance.vision/"),
            Err(HostGuardError::BackslashPresent)
        );
        assert_eq!(
            validate_testnet_url("https://testnet.binance.vision\\@evil.example/"),
            Err(HostGuardError::BackslashPresent)
        );
    }

    #[test]
    fn rejects_dirty_characters_and_fragments() {
        assert_eq!(validate_testnet_url(""), Err(HostGuardError::Empty));
        assert_eq!(
            validate_testnet_url(" https://testnet.binance.vision/"),
            Err(HostGuardError::WhitespaceOrControl)
        );
        assert_eq!(
            validate_testnet_url("https://testnet.binance.vision/a b"),
            Err(HostGuardError::WhitespaceOrControl)
        );
        assert_eq!(
            validate_testnet_url("https://testnet.binance.vision/\t"),
            Err(HostGuardError::WhitespaceOrControl)
        );
        assert_eq!(
            validate_testnet_url("https://testnet.binance.vision/#frag"),
            Err(HostGuardError::FragmentPresent)
        );
        // Cyrillic small letter a in place of the ASCII one.
        assert_eq!(
            validate_testnet_url("https://testnet.binance.vision/\u{430}"),
            Err(HostGuardError::NonAscii)
        );
        assert_eq!(
            validate_testnet_url("https://testnet.binance.vision/<x>"),
            Err(HostGuardError::InvalidCharacter)
        );
        assert_eq!(
            validate_testnet_url("https://"),
            Err(HostGuardError::MissingAuthority)
        );
        assert_eq!(
            validate_testnet_url("https:///api/v3/klines"),
            Err(HostGuardError::MissingAuthority)
        );
    }

    #[test]
    fn rejects_bad_paths_and_queries() {
        assert_eq!(
            validate_testnet_url("https://testnet.binance.vision/api//klines"),
            Err(HostGuardError::EmptyPathSegment)
        );
        assert_eq!(
            validate_testnet_url("https://testnet.binance.vision/api/../klines"),
            Err(HostGuardError::DotPathSegment)
        );
        assert_eq!(
            validate_testnet_url("https://testnet.binance.vision/api/./klines"),
            Err(HostGuardError::DotPathSegment)
        );
        assert_eq!(
            validate_testnet_url("https://testnet.binance.vision/api/v3/klines?"),
            Err(HostGuardError::EmptyQuery)
        );
        assert_eq!(
            validate_testnet_url("https://testnet.binance.vision/api/v3/klines?x=%zz"),
            Err(HostGuardError::InvalidPercentEscape)
        );
        assert_eq!(
            validate_testnet_url("https://testnet.binance.vision/api/v3/klines?x=%2"),
            Err(HostGuardError::InvalidPercentEscape)
        );
        assert!(is_testnet_url(
            "https://testnet.binance.vision/api/v3/klines?x=%2F%20"
        ));
        assert!(has_valid_percent_escapes("plain"));
        assert!(has_valid_percent_escapes("%41%42"));
        assert!(!has_valid_percent_escapes("%4"));
        assert!(!has_valid_percent_escapes("100%"));
    }

    #[test]
    fn bare_host_and_origin_validation() {
        assert!(is_testnet_host("testnet.binance.vision"));
        assert!(is_testnet_host("TESTNET.BINANCE.VISION"));
        assert_eq!(validate_testnet_host(""), Err(HostGuardError::Empty));
        assert_eq!(
            validate_testnet_host("testnet.binance.vision:443"),
            Err(HostGuardError::PortPresent)
        );
        assert_eq!(
            validate_testnet_host("user@testnet.binance.vision"),
            Err(HostGuardError::UserinfoPresent)
        );
        assert!(!is_testnet_host("testnet.binance.vision/api"));
        assert!(!is_testnet_host("sub.testnet.binance.vision"));

        assert_eq!(
            validate_testnet_origin("https://testnet.binance.vision"),
            Ok(TESTNET_HTTPS_ORIGIN)
        );
        assert!(is_testnet_origin("https://testnet.binance.vision/"));
        assert_eq!(
            validate_testnet_origin("https://testnet.binance.vision/api/v3/klines"),
            Err(HostGuardError::OriginHasPath)
        );
        assert_eq!(
            validate_testnet_origin("https://testnet.binance.vision/?x=1"),
            Err(HostGuardError::OriginHasQuery)
        );
        assert!(!is_testnet_origin("https://testnet.binance.vision:443"));
    }

    #[test]
    fn errors_never_echo_the_input_and_codes_are_stable() {
        let err = validate_testnet_url("https://secret@testnet.binance.vision/")
            .expect_err("userinfo must be refused");
        assert_eq!(err, HostGuardError::UserinfoPresent);
        assert_eq!(err.code(), "userinfo_present");
        assert!(!err.to_string().contains("secret"));
        assert_eq!(HostGuardError::HostMismatch.code(), "host_mismatch");
        assert_eq!(HostGuardError::PortPresent.code(), "port_present");
    }

    #[test]
    fn malformed_and_oversized_inputs_do_not_panic() {
        for input in ["", "h", "https", "https:", "https:/", "://", "@", ":", "%"] {
            assert!(validate_testnet_url(input).is_err(), "input: {input:?}");
            assert!(validate_testnet_host(input).is_err(), "host: {input:?}");
        }
        let long_url = format!("https://testnet.binance.vision/{}", "a".repeat(MAX_URL_LEN));
        assert_eq!(
            validate_testnet_url(&long_url),
            Err(HostGuardError::TooLong {
                len: long_url.len(),
                max: MAX_URL_LEN,
            })
        );
        let long_host = "a".repeat(MAX_HOST_LEN + 1);
        assert_eq!(
            validate_testnet_host(&long_host),
            Err(HostGuardError::TooLong {
                len: MAX_HOST_LEN + 1,
                max: MAX_HOST_LEN,
            })
        );
    }
}
