//! Testnet-only host guard for Binance Spot configuration.
//!
//! Step 3 of Trading Bot Expert talks only to the Binance Spot testnet.
//! This module is the pure-logic gate that every configured endpoint must
//! pass before any network code sees it:
//!
//! * the only allowed host is `testnet.binance.vision`;
//! * the only allowed scheme is `https`;
//! * known live Binance hosts are refused with a distinct error kind;
//! * every other host, including Binance-lookalike impostor hosts, is
//!   refused too, because the guard is an allowlist, not a denylist;
//! * URLs carrying credentials, fragments, IP-literal hosts, non-443
//!   ports, or API-key/signature query parameters are refused.
//!
//! The module performs no network or file I/O, holds no API keys, and
//! places no orders. It only classifies and validates strings, so it is
//! safe to run in CI with no network access. Allowing a testnet endpoint
//! says nothing about strategy quality or profitability.

use std::fmt;

/// The single host this build is allowed to contact.
pub const ALLOWED_TESTNET_HOST: &str = "testnet.binance.vision";

/// The canonical base URL of the Binance Spot testnet.
pub const ALLOWED_TESTNET_BASE_URL: &str = "https://testnet.binance.vision";

/// Well-known live Binance hosts, named so they can be refused with a
/// precise error. This list is diagnostic only: refusal does not depend
/// on it, because anything that is not the testnet host is refused.
pub const KNOWN_LIVE_BINANCE_HOSTS: &[&str] = &[
    "binance.com",
    "www.binance.com",
    "api.binance.com",
    "api1.binance.com",
    "api2.binance.com",
    "api3.binance.com",
    "api4.binance.com",
    "api-gcp.binance.com",
    "fapi.binance.com",
    "dapi.binance.com",
    "stream.binance.com",
    "binance.us",
    "api.binance.us",
    "data-api.binance.vision",
    "data-stream.binance.vision",
];

/// Query parameter names that would smuggle credentials into a URL.
/// Step 3 uses no API keys, so their presence is always a refusal.
pub const FORBIDDEN_QUERY_KEYS: &[&str] = &[
    "apikey",
    "api_key",
    "api-key",
    "x-mbx-apikey",
    "secret",
    "secretkey",
    "secret_key",
    "signature",
];

/// Classification of a bare host name (no scheme, port, or path).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HostClass {
    /// Exactly the allowed testnet host.
    AllowedTestnet,
    /// A known live Binance host, or any other Binance-operated host.
    KnownLiveBinance,
    /// Contains "binance" but is not a recognised Binance host, such as
    /// a lookalike subdomain of an unrelated domain.
    BinanceLikeImpostor,
    /// A syntactically valid host that is simply not allowed.
    UnknownHost,
    /// An IPv4 or IPv6 literal; endpoints must use the testnet name.
    IpLiteral,
    /// Not a syntactically valid host name at all.
    Malformed,
}

impl HostClass {
    /// Whether this class may be contacted. Only the testnet qualifies.
    pub fn is_allowed(&self) -> bool {
        matches!(self, HostClass::AllowedTestnet)
    }

    /// Short stable label for logs and error messages.
    pub fn label(&self) -> &'static str {
        match self {
            HostClass::AllowedTestnet => "allowed-testnet",
            HostClass::KnownLiveBinance => "known-live-binance",
            HostClass::BinanceLikeImpostor => "binance-like-impostor",
            HostClass::UnknownHost => "unknown-host",
            HostClass::IpLiteral => "ip-literal",
            HostClass::Malformed => "malformed-host",
        }
    }
}

/// Why the guard refused an input.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RejectionKind {
    /// Input was empty or only whitespace.
    EmptyInput,
    /// Input could not be parsed as a URL at all.
    MalformedUrl,
    /// Scheme was not `https`.
    UnsupportedScheme,
    /// URL contained userinfo (`user:pass@host` style credentials).
    CredentialsInUrl,
    /// Host was an IP literal instead of the testnet name.
    IpLiteralHost,
    /// Host was not a syntactically valid host name.
    MalformedHost,
    /// Host is a known live Binance host. Always refused in this build.
    KnownLiveBinanceHost,
    /// Host impersonates Binance without being a recognised host.
    BinanceLikeHost,
    /// Host is valid but is not the testnet host.
    UnknownHost,
    /// Port was present and was not an allowed explicit 443.
    UnsupportedPort,
    /// URL contained a `#fragment`, which endpoints must not carry.
    FragmentNotAllowed,
    /// A base URL carried a query string.
    QueryNotAllowedInBaseUrl,
    /// A base URL carried a path other than `/`.
    PathNotAllowedInBaseUrl,
    /// Path was malformed, traversing, or otherwise unsafe.
    InvalidPath,
    /// Query was malformed or carried a forbidden credential key.
    InvalidQuery,
}

impl RejectionKind {
    /// Short stable label for logs and error messages.
    pub fn label(&self) -> &'static str {
        match self {
            RejectionKind::EmptyInput => "empty-input",
            RejectionKind::MalformedUrl => "malformed-url",
            RejectionKind::UnsupportedScheme => "unsupported-scheme",
            RejectionKind::CredentialsInUrl => "credentials-in-url",
            RejectionKind::IpLiteralHost => "ip-literal-host",
            RejectionKind::MalformedHost => "malformed-host",
            RejectionKind::KnownLiveBinanceHost => "known-live-binance-host",
            RejectionKind::BinanceLikeHost => "binance-like-host",
            RejectionKind::UnknownHost => "unknown-host",
            RejectionKind::UnsupportedPort => "unsupported-port",
            RejectionKind::FragmentNotAllowed => "fragment-not-allowed",
            RejectionKind::QueryNotAllowedInBaseUrl => "query-not-allowed-in-base-url",
            RejectionKind::PathNotAllowedInBaseUrl => "path-not-allowed-in-base-url",
            RejectionKind::InvalidPath => "invalid-path",
            RejectionKind::InvalidQuery => "invalid-query",
        }
    }
}

/// A refusal from the guard. `detail` never echoes credentials: when the
/// input carried userinfo, the host and detail omit it entirely.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GuardRejection {
    /// Machine-readable reason for the refusal.
    pub kind: RejectionKind,
    /// Normalised host involved, when one could be extracted safely.
    pub host: Option<String>,
    /// Human-readable explanation, safe to log.
    pub detail: String,
}

impl GuardRejection {
    /// Build a rejection from its parts.
    pub fn new(kind: RejectionKind, host: Option<String>, detail: String) -> Self {
        Self { kind, host, detail }
    }

    /// Whether this refusal was specifically a live/impostor Binance host.
    pub fn is_live_refusal(&self) -> bool {
        matches!(
            self.kind,
            RejectionKind::KnownLiveBinanceHost | RejectionKind::BinanceLikeHost
        )
    }
}

impl fmt::Display for GuardRejection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let label = self.kind.label();
        let detail = &self.detail;
        match &self.host {
            Some(host) => write!(f, "{label} (host {host}): {detail}"),
            None => write!(f, "{label}: {detail}"),
        }
    }
}

impl std::error::Error for GuardRejection {}

/// Whether a URL is being validated as a base URL or a full endpoint.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UrlMode {
    /// Base URL: scheme and host only, path `/`, no query.
    Base,
    /// Endpoint URL: a path and an optional query are allowed.
    Endpoint,
}

/// An endpoint that passed the guard. Construction outside this module
/// is possible since fields are public, so callers should obtain values
/// from the validation functions rather than assembling them by hand.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApprovedEndpoint {
    /// Always `https`.
    pub scheme: String,
    /// Normalised host; always the testnet host for validated values.
    pub host: String,
    /// Explicit port from the input, if any. Only 443 can pass.
    pub port: Option<u16>,
    /// Path, always starting with `/`.
    pub path: String,
    /// Query string without the leading `?`, if present.
    pub query: Option<String>,
    /// Canonical URL: default port dropped, host lowercased.
    pub url: String,
}

impl ApprovedEndpoint {
    /// Whether this endpoint points at the allowed testnet host.
    pub fn is_testnet(&self) -> bool {
        self.host == ALLOWED_TESTNET_HOST
    }

    /// Canonical base URL (`https://` plus host) for this endpoint.
    pub fn base_url(&self) -> String {
        let host = &self.host;
        format!("https://{host}")
    }

    /// Path plus `?query` when a query is present.
    pub fn path_and_query(&self) -> String {
        match &self.query {
            Some(query) => {
                let path = &self.path;
                format!("{path}?{query}")
            }
            None => self.path.clone(),
        }
    }
}

/// Configurable guard. The default allows an explicit `:443` port;
/// stricter callers can forbid even that.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TestnetGuard {
    /// Whether an explicit `:443` in the authority is accepted.
    pub allow_explicit_port_443: bool,
}

impl Default for TestnetGuard {
    fn default() -> Self {
        Self {
            allow_explicit_port_443: true,
        }
    }
}

impl TestnetGuard {
    /// Guard with default settings (explicit `:443` accepted).
    pub fn new() -> Self {
        Self::default()
    }

    /// Guard with an explicit choice about the `:443` port.
    pub fn with_explicit_port_443_allowed(allowed: bool) -> Self {
        Self {
            allow_explicit_port_443: allowed,
        }
    }

    /// Validate a bare host name, returning its normalised form.
    pub fn validate_host(&self, raw: &str) -> Result<String, GuardRejection> {
        if raw.trim().is_empty() {
            return Err(GuardRejection::new(
                RejectionKind::EmptyInput,
                None,
                "host is empty".to_string(),
            ));
        }
        match classify_host(raw) {
            HostClass::AllowedTestnet => match normalize_host(raw) {
                Some(host) => Ok(host),
                None => Err(GuardRejection::new(
                    RejectionKind::MalformedHost,
                    None,
                    "host could not be normalised".to_string(),
                )),
            },
            class => Err(rejection_for_host_class(class, raw)),
        }
    }

    /// Validate a URL in the given mode.
    pub fn validate_url_with_mode(
        &self,
        raw: &str,
        mode: UrlMode,
    ) -> Result<ApprovedEndpoint, GuardRejection> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Err(GuardRejection::new(
                RejectionKind::EmptyInput,
                None,
                "URL is empty".to_string(),
            ));
        }
        if trimmed
            .chars()
            .any(|c| c.is_control() || c == ' ' || c == '\\')
        {
            return Err(GuardRejection::new(
                RejectionKind::MalformedUrl,
                None,
                "URL contains whitespace, control characters, or backslashes".to_string(),
            ));
        }
        let scheme_end = match trimmed.find("://") {
            Some(index) => index,
            None => {
                return Err(GuardRejection::new(
                    RejectionKind::MalformedUrl,
                    None,
                    "URL has no scheme separator".to_string(),
                ));
            }
        };
        let scheme_raw = &trimmed[..scheme_end];
        let scheme_is_well_formed = !scheme_raw.is_empty()
            && scheme_raw
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '+' || c == '-' || c == '.');
        if !scheme_is_well_formed {
            return Err(GuardRejection::new(
                RejectionKind::MalformedUrl,
                None,
                "URL scheme is malformed".to_string(),
            ));
        }
        if !scheme_raw.eq_ignore_ascii_case("https") {
            let scheme = scheme_raw.to_ascii_lowercase();
            return Err(GuardRejection::new(
                RejectionKind::UnsupportedScheme,
                None,
                format!("scheme {scheme} is refused; only https to the testnet is allowed"),
            ));
        }
        let rest = &trimmed[scheme_end.saturating_add(3)..];
        if rest.is_empty() {
            return Err(GuardRejection::new(
                RejectionKind::MalformedUrl,
                None,
                "URL has no host".to_string(),
            ));
        }
        if rest.contains('#') {
            return Err(GuardRejection::new(
                RejectionKind::FragmentNotAllowed,
                None,
                "URL fragments are not allowed on endpoints".to_string(),
            ));
        }
        let authority_end = rest.find(['/', '?']).unwrap_or(rest.len());
        let authority = &rest[..authority_end];
        let remainder = &rest[authority_end..];
        if authority.is_empty() {
            return Err(GuardRejection::new(
                RejectionKind::MalformedUrl,
                None,
                "URL has an empty authority".to_string(),
            ));
        }
        if authority.contains('@') {
            return Err(GuardRejection::new(
                RejectionKind::CredentialsInUrl,
                None,
                "URLs with embedded credentials are refused".to_string(),
            ));
        }
        if authority.starts_with('[') {
            return Err(GuardRejection::new(
                RejectionKind::IpLiteralHost,
                None,
                "IP-literal hosts are refused; use the testnet host name".to_string(),
            ));
        }
        let (host_raw, port) = self.split_authority_port(authority)?;
        let host = self.validate_host(host_raw)?;
        let (path_raw, query_raw) = match remainder.find('?') {
            Some(index) => (&remainder[..index], Some(&remainder[index + 1..])),
            None => (remainder, None),
        };
        let path = if path_raw.is_empty() {
            "/".to_string()
        } else {
            path_raw.to_string()
        };
        if mode == UrlMode::Base && query_raw.is_some() {
            return Err(GuardRejection::new(
                RejectionKind::QueryNotAllowedInBaseUrl,
                Some(host),
                "a base URL must not carry a query string".to_string(),
            ));
        }
        if mode == UrlMode::Base && path != "/" {
            return Err(GuardRejection::new(
                RejectionKind::PathNotAllowedInBaseUrl,
                Some(host),
                "a base URL must not carry a path".to_string(),
            ));
        }
        validate_endpoint_path(&path)?;
        let query = match query_raw {
            Some(text) => {
                validate_query(text)?;
                Some(text.to_string())
            }
            None => None,
        };
        let mut url = format!("https://{host}{path}");
        if let Some(text) = &query {
            url.push('?');
            url.push_str(text);
        }
        Ok(ApprovedEndpoint {
            scheme: "https".to_string(),
            host,
            port,
            path,
            query,
            url,
        })
    }

    /// Split `host[:port]`, enforcing the port policy.
    pub fn split_authority_port<'a>(
        &self,
        authority: &'a str,
    ) -> Result<(&'a str, Option<u16>), GuardRejection> {
        let colon = match authority.rfind(':') {
            Some(index) => index,
            None => return Ok((authority, None)),
        };
        let host_raw = &authority[..colon];
        let port_raw = &authority[colon + 1..];
        if host_raw.contains(':') {
            return Err(GuardRejection::new(
                RejectionKind::IpLiteralHost,
                None,
                "IP-literal hosts are refused; use the testnet host name".to_string(),
            ));
        }
        let port_is_digits = !port_raw.is_empty() && port_raw.chars().all(|c| c.is_ascii_digit());
        if !port_is_digits {
            return Err(GuardRejection::new(
                RejectionKind::UnsupportedPort,
                normalize_host(host_raw),
                "port is missing or not numeric".to_string(),
            ));
        }
        let port_value = match port_raw.parse::<u32>() {
            Ok(value) => value,
            Err(_) => {
                return Err(GuardRejection::new(
                    RejectionKind::UnsupportedPort,
                    normalize_host(host_raw),
                    "port is out of range".to_string(),
                ));
            }
        };
        if port_value != 443 {
            return Err(GuardRejection::new(
                RejectionKind::UnsupportedPort,
                normalize_host(host_raw),
                format!("port {port_value} is refused; only the https default is allowed"),
            ));
        }
        if !self.allow_explicit_port_443 {
            return Err(GuardRejection::new(
                RejectionKind::UnsupportedPort,
                normalize_host(host_raw),
                "an explicit port is refused by this guard".to_string(),
            ));
        }
        Ok((host_raw, Some(443)))
    }

    /// Validate a full endpoint URL (path and query allowed).
    pub fn validate_endpoint_url(&self, raw: &str) -> Result<ApprovedEndpoint, GuardRejection> {
        self.validate_url_with_mode(raw, UrlMode::Endpoint)
    }

    /// Validate a base URL (no path beyond `/`, no query).
    pub fn validate_base_url(&self, raw: &str) -> Result<ApprovedEndpoint, GuardRejection> {
        self.validate_url_with_mode(raw, UrlMode::Base)
    }

    /// Build a testnet URL from a path and optional query. The host is
    /// taken from the allowlist constant, never from caller input.
    pub fn build_url(&self, path: &str, query: Option<&str>) -> Result<String, GuardRejection> {
        validate_endpoint_path(path)?;
        let mut url = format!("{ALLOWED_TESTNET_BASE_URL}{path}");
        if let Some(text) = query {
            validate_query(text)?;
            url.push('?');
            url.push_str(text);
        }
        Ok(url)
    }
}

/// Normalise a bare host name: trim, lowercase, drop one trailing dot.
/// Returns `None` for anything that is not a valid ASCII host name,
/// which also refuses Unicode homographs and percent-encoded hosts.
pub fn normalize_host(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 254 {
        return None;
    }
    if !trimmed.is_ascii() {
        return None;
    }
    let has_forbidden = trimmed.chars().any(|c| {
        c.is_control()
            || c == ' '
            || c == '_'
            || c == '%'
            || c == ':'
            || c == '/'
            || c == '@'
            || c == '#'
            || c == '?'
            || c == '['
            || c == ']'
    });
    if has_forbidden {
        return None;
    }
    let without_dot = trimmed.strip_suffix('.').unwrap_or(trimmed);
    if without_dot.is_empty()
        || without_dot.len() > 253
        || without_dot.starts_with('.')
        || without_dot.ends_with('.')
    {
        return None;
    }
    let lowered = without_dot.to_ascii_lowercase();
    for label in lowered.split('.') {
        let label_is_valid = !label.is_empty()
            && label.len() <= 63
            && !label.starts_with('-')
            && !label.ends_with('-')
            && label.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
        if !label_is_valid {
            return None;
        }
    }
    Some(lowered)
}

/// Whether the input is an IPv4 or bracketed IPv6 literal.
pub fn is_ip_literal_host(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.starts_with('[') && trimmed.contains(']') {
        return true;
    }
    let mut label_count: usize = 0;
    for label in trimmed.split('.') {
        let label_is_numeric =
            !label.is_empty() && label.len() <= 3 && label.chars().all(|c| c.is_ascii_digit());
        if !label_is_numeric {
            return false;
        }
        label_count = label_count.saturating_add(1);
    }
    label_count == 4
}

/// Whether the host is a known live Binance host. Covers the named list
/// plus any subdomain of the live Binance domains, so a live host that
/// is missing from the list is still classified precisely.
pub fn is_known_live_binance_host(raw: &str) -> bool {
    let host = match normalize_host(raw) {
        Some(host) => host,
        None => return false,
    };
    if host == ALLOWED_TESTNET_HOST {
        return false;
    }
    if KNOWN_LIVE_BINANCE_HOSTS.iter().any(|known| *known == host) {
        return true;
    }
    host == "binance.com"
        || host.ends_with(".binance.com")
        || host == "binance.us"
        || host.ends_with(".binance.us")
        || host.ends_with(".binance.vision")
}

/// Whether the host mentions Binance without being the testnet host or a
/// recognised live host: the classic lookalike shape.
pub fn is_binance_like_host(raw: &str) -> bool {
    match normalize_host(raw) {
        Some(host) => host != ALLOWED_TESTNET_HOST && host.contains("binance"),
        None => false,
    }
}

/// Classify a bare host name. Anything other than the exact testnet host
/// is a refusal class; the class only explains which kind of refusal.
pub fn classify_host(raw: &str) -> HostClass {
    if is_ip_literal_host(raw) {
        return HostClass::IpLiteral;
    }
    let host = match normalize_host(raw) {
        Some(host) => host,
        None => return HostClass::Malformed,
    };
    if host == ALLOWED_TESTNET_HOST {
        HostClass::AllowedTestnet
    } else if is_known_live_binance_host(&host) {
        HostClass::KnownLiveBinance
    } else if host.contains("binance") {
        HostClass::BinanceLikeImpostor
    } else {
        HostClass::UnknownHost
    }
}

/// Build the rejection matching a non-allowed host class.
pub fn rejection_for_host_class(class: HostClass, raw: &str) -> GuardRejection {
    let host = normalize_host(raw);
    match class {
        HostClass::AllowedTestnet => GuardRejection::new(
            RejectionKind::MalformedHost,
            host,
            "host is allowed and has no rejection".to_string(),
        ),
        HostClass::KnownLiveBinance => GuardRejection::new(
            RejectionKind::KnownLiveBinanceHost,
            host,
            "live Binance hosts are refused; only the Spot testnet is allowed".to_string(),
        ),
        HostClass::BinanceLikeImpostor => GuardRejection::new(
            RejectionKind::BinanceLikeHost,
            host,
            "Binance-lookalike hosts are refused; only the Spot testnet is allowed".to_string(),
        ),
        HostClass::UnknownHost => GuardRejection::new(
            RejectionKind::UnknownHost,
            host,
            "host is not the Binance Spot testnet host".to_string(),
        ),
        HostClass::IpLiteral => GuardRejection::new(
            RejectionKind::IpLiteralHost,
            None,
            "IP-literal hosts are refused; use the testnet host name".to_string(),
        ),
        HostClass::Malformed => GuardRejection::new(
            RejectionKind::MalformedHost,
            None,
            "host is not a valid ASCII host name".to_string(),
        ),
    }
}

/// Whether every `%` in the text is followed by two hex digits.
pub fn has_valid_percent_encoding(text: &str) -> bool {
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c == '%' {
            let first = chars.next();
            let second = chars.next();
            let pair_is_hex = match (first, second) {
                (Some(a), Some(b)) => a.is_ascii_hexdigit() && b.is_ascii_hexdigit(),
                _ => false,
            };
            if !pair_is_hex {
                return false;
            }
        }
    }
    true
}

/// Validate an endpoint path: absolute, no traversal, no smuggled
/// separators, no whitespace or fragment/query markers.
pub fn validate_endpoint_path(path: &str) -> Result<(), GuardRejection> {
    let invalid = |detail: &str| {
        GuardRejection::new(
            RejectionKind::InvalidPath,
            Some(ALLOWED_TESTNET_HOST.to_string()),
            detail.to_string(),
        )
    };
    if path.is_empty() || !path.starts_with('/') {
        return Err(invalid("path must start with /"));
    }
    if path.starts_with("//") {
        return Err(invalid("path must not start with //"));
    }
    if path
        .chars()
        .any(|c| c.is_control() || c == ' ' || c == '\\' || c == '#' || c == '?')
    {
        return Err(invalid("path contains forbidden characters"));
    }
    if !has_valid_percent_encoding(path) {
        return Err(invalid("path has malformed percent-encoding"));
    }
    let lowered = path.to_ascii_lowercase();
    if lowered.contains("%2e") || lowered.contains("%2f") || lowered.contains("%5c") {
        return Err(invalid("path contains encoded separators or dots"));
    }
    for segment in path.split('/') {
        if segment == ".." || segment == "." {
            return Err(invalid("path must not contain dot segments"));
        }
    }
    Ok(())
}

/// Validate a query string: well-formed pairs, no forbidden credential
/// keys, no whitespace, fragments, or malformed percent-encoding.
pub fn validate_query(query: &str) -> Result<(), GuardRejection> {
    let invalid = |detail: String| {
        GuardRejection::new(
            RejectionKind::InvalidQuery,
            Some(ALLOWED_TESTNET_HOST.to_string()),
            detail,
        )
    };
    if query.is_empty() {
        return Err(invalid("query is empty".to_string()));
    }
    if query
        .chars()
        .any(|c| c.is_control() || c == ' ' || c == '\\' || c == '#' || c == ';')
    {
        return Err(invalid("query contains forbidden characters".to_string()));
    }
    if !has_valid_percent_encoding(query) {
        return Err(invalid("query has malformed percent-encoding".to_string()));
    }
    for pair in query.split('&') {
        if pair.is_empty() {
            return Err(invalid("query contains an empty pair".to_string()));
        }
        let key = match pair.find('=') {
            Some(index) => &pair[..index],
            None => pair,
        };
        if key.is_empty() {
            return Err(invalid("query contains an empty key".to_string()));
        }
        let lowered_key = key.to_ascii_lowercase();
        if FORBIDDEN_QUERY_KEYS
            .iter()
            .any(|forbidden| *forbidden == lowered_key)
        {
            return Err(invalid(format!(
                "query key {lowered_key} is refused; this build uses no API keys"
            )));
        }
    }
    Ok(())
}

/// Validate a bare host name with the default guard.
pub fn validate_host(raw: &str) -> Result<String, GuardRejection> {
    TestnetGuard::default().validate_host(raw)
}

/// Validate a full endpoint URL with the default guard.
pub fn validate_endpoint_url(raw: &str) -> Result<ApprovedEndpoint, GuardRejection> {
    TestnetGuard::default().validate_endpoint_url(raw)
}

/// Validate a base URL with the default guard.
pub fn validate_base_url(raw: &str) -> Result<ApprovedEndpoint, GuardRejection> {
    TestnetGuard::default().validate_base_url(raw)
}

/// Resolve an optional configured base URL. `None` means "use the
/// testnet default"; a present value must pass the guard, and a present
/// but empty value is an error rather than a silent default, so a
/// misconfigured environment cannot quietly change the endpoint.
pub fn ensure_testnet_base_url(configured: Option<&str>) -> Result<String, GuardRejection> {
    match configured {
        None => Ok(ALLOWED_TESTNET_BASE_URL.to_string()),
        Some(raw) => Ok(validate_base_url(raw)?.base_url()),
    }
}

/// Build a testnet URL from a path and optional query, with the host
/// taken from the allowlist constant rather than caller input.
pub fn build_testnet_url(path: &str, query: Option<&str>) -> Result<String, GuardRejection> {
    TestnetGuard::default().build_url(path, query)
}

/// The canonical testnet base URL.
pub fn canonical_testnet_base_url() -> &'static str {
    ALLOWED_TESTNET_BASE_URL
}

#[cfg(test)]
mod tests {
    use super::*;

    fn endpoint_rejection(raw: &str) -> GuardRejection {
        match validate_endpoint_url(raw) {
            Ok(endpoint) => panic!("expected refusal, got {}", endpoint.url),
            Err(rejection) => rejection,
        }
    }

    fn host_rejection(raw: &str) -> GuardRejection {
        match validate_host(raw) {
            Ok(host) => panic!("expected refusal, got host {host}"),
            Err(rejection) => rejection,
        }
    }

    #[test]
    fn exact_testnet_host_is_allowed_and_normalised() {
        assert_eq!(
            classify_host(ALLOWED_TESTNET_HOST),
            HostClass::AllowedTestnet
        );
        assert!(classify_host(ALLOWED_TESTNET_HOST).is_allowed());
        let normalised = validate_host("Testnet.Binance.Vision.").expect("testnet host");
        assert_eq!(normalised, ALLOWED_TESTNET_HOST);
        assert_eq!(canonical_testnet_base_url(), ALLOWED_TESTNET_BASE_URL);
    }

    #[test]
    fn every_known_live_host_is_refused() {
        for host in KNOWN_LIVE_BINANCE_HOSTS {
            assert_eq!(classify_host(host), HostClass::KnownLiveBinance);
            assert!(is_known_live_binance_host(host));
            let rejection = host_rejection(host);
            assert_eq!(rejection.kind, RejectionKind::KnownLiveBinanceHost);
            assert!(rejection.is_live_refusal());
            let url = format!("https://{host}/api/v3/klines");
            assert_eq!(
                endpoint_rejection(&url).kind,
                RejectionKind::KnownLiveBinanceHost
            );
        }
        // An unlisted live subdomain is still classified as live.
        assert_eq!(
            classify_host("api9.binance.com"),
            HostClass::KnownLiveBinance
        );
        assert_eq!(
            classify_host("other.binance.vision"),
            HostClass::KnownLiveBinance
        );
    }

    #[test]
    fn unknown_and_impostor_hosts_are_refused() {
        assert_eq!(classify_host("example.com"), HostClass::UnknownHost);
        assert_eq!(
            host_rejection("example.com").kind,
            RejectionKind::UnknownHost
        );
        let impostors = [
            "testnet.binance.vision.evil.example",
            "fakebinance.example",
            "binance-testnet.example",
            "testnet-binance-vision.example",
        ];
        for host in impostors {
            assert_eq!(classify_host(host), HostClass::BinanceLikeImpostor);
            assert!(is_binance_like_host(host));
            assert_eq!(host_rejection(host).kind, RejectionKind::BinanceLikeHost);
        }
    }

    #[test]
    fn testnet_endpoint_url_with_query_is_approved() {
        let raw = "https://testnet.binance.vision/api/v3/klines?symbol=BTCUSDT&interval=15m";
        let endpoint = validate_endpoint_url(raw).expect("testnet endpoint");
        assert!(endpoint.is_testnet());
        assert_eq!(endpoint.scheme, "https");
        assert_eq!(endpoint.host, ALLOWED_TESTNET_HOST);
        assert_eq!(endpoint.port, None);
        assert_eq!(endpoint.path, "/api/v3/klines");
        assert_eq!(
            endpoint.query.as_deref(),
            Some("symbol=BTCUSDT&interval=15m")
        );
        assert_eq!(endpoint.url, raw);
        assert_eq!(endpoint.base_url(), ALLOWED_TESTNET_BASE_URL);
        assert_eq!(
            endpoint.path_and_query(),
            "/api/v3/klines?symbol=BTCUSDT&interval=15m"
        );
    }

    #[test]
    fn non_https_schemes_are_refused() {
        for raw in [
            "http://testnet.binance.vision/api/v3/klines",
            "ws://testnet.binance.vision/ws",
            "wss://testnet.binance.vision/ws",
            "ftp://testnet.binance.vision/",
        ] {
            assert_eq!(
                endpoint_rejection(raw).kind,
                RejectionKind::UnsupportedScheme
            );
        }
        assert_eq!(
            endpoint_rejection("testnet.binance.vision/api/v3/klines").kind,
            RejectionKind::MalformedUrl
        );
    }

    #[test]
    fn credential_and_fragment_tricks_are_refused() {
        let userinfo = "https://testnet.binance.vision@evil.example/api/v3/klines";
        let rejection = endpoint_rejection(userinfo);
        assert_eq!(rejection.kind, RejectionKind::CredentialsInUrl);
        assert_eq!(rejection.host, None);
        let with_password = "https://user:secret@testnet.binance.vision/";
        assert_eq!(
            endpoint_rejection(with_password).kind,
            RejectionKind::CredentialsInUrl
        );
        let fragment = "https://evil.example#@testnet.binance.vision/";
        assert_eq!(
            endpoint_rejection(fragment).kind,
            RejectionKind::FragmentNotAllowed
        );
    }

    #[test]
    fn port_policy_allows_only_explicit_443() {
        let endpoint = validate_endpoint_url("https://testnet.binance.vision:443/api/v3/ping")
            .expect("explicit 443");
        assert_eq!(endpoint.port, Some(443));
        assert_eq!(endpoint.url, "https://testnet.binance.vision/api/v3/ping");
        for raw in [
            "https://testnet.binance.vision:8443/api/v3/ping",
            "https://testnet.binance.vision:80/api/v3/ping",
            "https://testnet.binance.vision:/api/v3/ping",
            "https://testnet.binance.vision:99999/api/v3/ping",
        ] {
            assert_eq!(endpoint_rejection(raw).kind, RejectionKind::UnsupportedPort);
        }
        let strict = TestnetGuard::with_explicit_port_443_allowed(false);
        let refused = strict.validate_endpoint_url("https://testnet.binance.vision:443/");
        match refused {
            Ok(endpoint) => panic!("expected refusal, got {}", endpoint.url),
            Err(rejection) => {
                assert_eq!(rejection.kind, RejectionKind::UnsupportedPort);
            }
        }
    }

    #[test]
    fn base_url_rules_and_default_resolution() {
        assert_eq!(
            ensure_testnet_base_url(None).expect("default base"),
            ALLOWED_TESTNET_BASE_URL
        );
        assert_eq!(
            ensure_testnet_base_url(Some("https://TESTNET.BINANCE.VISION/"))
                .expect("explicit base"),
            ALLOWED_TESTNET_BASE_URL
        );
        match ensure_testnet_base_url(Some("")) {
            Ok(url) => panic!("expected refusal, got {url}"),
            Err(rejection) => assert_eq!(rejection.kind, RejectionKind::EmptyInput),
        }
        match validate_base_url("https://testnet.binance.vision/api") {
            Ok(endpoint) => panic!("expected refusal, got {}", endpoint.url),
            Err(rejection) => {
                assert_eq!(rejection.kind, RejectionKind::PathNotAllowedInBaseUrl);
            }
        }
        match validate_base_url("https://testnet.binance.vision/?symbol=BTCUSDT") {
            Ok(endpoint) => panic!("expected refusal, got {}", endpoint.url),
            Err(rejection) => {
                assert_eq!(rejection.kind, RejectionKind::QueryNotAllowedInBaseUrl);
            }
        }
    }

    #[test]
    fn malformed_and_ip_hosts_are_refused_without_panicking() {
        for raw in ["", "   ", "https://", "https:///api/v3/klines"] {
            let kind = endpoint_rejection(raw).kind;
            assert!(matches!(
                kind,
                RejectionKind::EmptyInput | RejectionKind::MalformedUrl
            ));
        }
        assert_eq!(
            classify_host("testnet..binance.vision"),
            HostClass::Malformed
        );
        assert_eq!(
            endpoint_rejection("https://testnet..binance.vision/").kind,
            RejectionKind::MalformedHost
        );
        let homograph = "https://testnet.binance.visi\u{00f3}n/";
        assert_eq!(
            endpoint_rejection(homograph).kind,
            RejectionKind::MalformedHost
        );
        assert_eq!(classify_host("127.0.0.1"), HostClass::IpLiteral);
        assert!(is_ip_literal_host("[::1]"));
        assert_eq!(
            endpoint_rejection("https://127.0.0.1/api/v3/klines").kind,
            RejectionKind::IpLiteralHost
        );
        assert_eq!(
            endpoint_rejection("https://[::1]/api/v3/klines").kind,
            RejectionKind::IpLiteralHost
        );
    }

    #[test]
    fn build_testnet_url_uses_constant_host_and_validates_parts() {
        let url = build_testnet_url(
            "/api/v3/klines",
            Some("symbol=BTCUSDT&interval=15m&limit=500"),
        )
        .expect("built url");
        assert_eq!(
            url,
            "https://testnet.binance.vision/api/v3/klines?symbol=BTCUSDT&interval=15m&limit=500"
        );
        assert_eq!(
            build_testnet_url("/api/v3/ping", None).expect("built ping url"),
            "https://testnet.binance.vision/api/v3/ping"
        );
        for path in [
            "api/v3/klines",
            "/api/../secret",
            "//evil.example/x",
            "/a b",
        ] {
            match build_testnet_url(path, None) {
                Ok(url) => panic!("expected refusal, got {url}"),
                Err(rejection) => {
                    assert_eq!(rejection.kind, RejectionKind::InvalidPath);
                }
            }
        }
    }

    #[test]
    fn credential_query_keys_are_refused() {
        for query in [
            "symbol=BTCUSDT&signature=abc",
            "apiKey=abc",
            "x-mbx-apikey=abc",
            "symbol=BTCUSDT&&interval=15m",
            "",
        ] {
            match build_testnet_url("/api/v3/klines", Some(query)) {
                Ok(url) => panic!("expected refusal, got {url}"),
                Err(rejection) => {
                    assert_eq!(rejection.kind, RejectionKind::InvalidQuery);
                }
            }
        }
        let raw = "https://testnet.binance.vision/api/v3/klines?signature=abc";
        assert_eq!(endpoint_rejection(raw).kind, RejectionKind::InvalidQuery);
    }

    #[test]
    fn rejection_display_is_log_safe_and_labelled() {
        let rejection = host_rejection("api.binance.com");
        let text = format!("{rejection}");
        assert!(text.contains("known-live-binance-host"));
        assert!(text.contains("api.binance.com"));
        assert_eq!(
            RejectionKind::KnownLiveBinanceHost.label(),
            "known-live-binance-host"
        );
        assert_eq!(HostClass::AllowedTestnet.label(), "allowed-testnet");
        assert!(!HostClass::UnknownHost.is_allowed());
        let guard = TestnetGuard::new();
        assert!(guard.allow_explicit_port_443);
        assert_eq!(guard, TestnetGuard::default());
    }
}
