//! Redaction of sensitive values before they reach logs or diagnostics.
//!
//! Trading Bot Expert Step 2 runs against Binance Spot testnet only and
//! holds no API keys, but configuration handling must never assume that:
//! any value that looks like a credential is masked before display. This
//! module is deliberately dependency-free and market-agnostic. It offers
//! three layers of protection:
//!
//! * [`redact_value`] masks a single value, keeping only a short suffix
//!   of long values so operators can tell *which* credential was loaded
//!   without seeing the credential itself.
//! * [`is_sensitive_key`] and [`redact_pairs`] mask values by key name,
//!   for structured configuration dumps.
//! * [`redact_text`] and [`redact_url`] scrub free-form text (log lines,
//!   error messages, URLs) for `key=value` / `key: value` patterns.
//!
//! [`SensitiveValue`] wraps a secret so that even an accidental
//! `{:?}` or `{}` format prints the mask instead of the contents.
//!
//! Redaction never reveals the length of a secret: masks are fixed
//! width regardless of input size. Empty input stays empty, so an
//! unset value remains visibly unset rather than looking configured.

use std::fmt;

/// Fixed mask substituted for a redacted value.
///
/// The width is constant so the mask leaks nothing about the length
/// of the value it replaced.
pub const REDACTED: &str = "***";

/// Number of trailing characters [`redact_value`] keeps for long values.
pub const DEFAULT_VISIBLE_SUFFIX: usize = 4;

/// Minimum character count before [`redact_value`] shows any suffix.
///
/// Short values are masked completely: revealing four characters of a
/// six-character secret would disclose most of it.
pub const MIN_LENGTH_FOR_SUFFIX: usize = 9;

/// Key fragments that mark a configuration entry as sensitive.
///
/// Matching is segment based (see [`is_sensitive_key`]), so `author`
/// does not match `auth`-style fragments and `tokenizer` does not
/// match `token`.
pub const SENSITIVE_KEY_PARTS: &[&str] = &[
    "api_key",
    "apikey",
    "secret",
    "password",
    "passwd",
    "passphrase",
    "token",
    "private_key",
    "authorization",
    "credential",
    "credentials",
    "signature",
    "session",
    "cookie",
];

/// Literal key spellings recognised by [`redact_text`] in free-form text.
///
/// Ordered longest-first so `access_token` wins over `token` when both
/// could match at the same position.
pub const SENSITIVE_TEXT_KEYS: &[&str] = &[
    "access_token",
    "refresh_token",
    "authorization",
    "private_key",
    "passphrase",
    "credential",
    "credentials",
    "signature",
    "password",
    "api_key",
    "api-key",
    "apikey",
    "passwd",
    "secret",
    "cookie",
    "session",
    "token",
];

/// How much of a value a redaction leaves visible.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RedactionStyle {
    /// Replace the whole value with [`REDACTED`].
    Full,
    /// Keep the last `n` characters, e.g. `***wxyz`.
    KeepSuffix(usize),
    /// Keep the first `prefix` and last `suffix` characters,
    /// e.g. `ab***yz`.
    KeepPrefixSuffix {
        /// Number of leading characters kept visible.
        prefix: usize,
        /// Number of trailing characters kept visible.
        suffix: usize,
    },
}

impl Default for RedactionStyle {
    fn default() -> Self {
        RedactionStyle::KeepSuffix(DEFAULT_VISIBLE_SUFFIX)
    }
}

/// A secret string whose `Debug` and `Display` output is always masked.
///
/// The inner value is only reachable through [`SensitiveValue::expose`],
/// which makes every deliberate use of the real secret greppable.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct SensitiveValue {
    inner: String,
}

impl SensitiveValue {
    /// Wrap a secret value.
    pub fn new(value: impl Into<String>) -> Self {
        SensitiveValue {
            inner: value.into(),
        }
    }

    /// Borrow the real secret. Call sites should be rare and auditable.
    pub fn expose(&self) -> &str {
        &self.inner
    }

    /// Whether the wrapped value is empty (i.e. not configured).
    pub fn is_empty(&self) -> bool {
        self.inner.is_empty()
    }

    /// Character count of the wrapped value, without revealing it.
    pub fn char_len(&self) -> usize {
        self.inner.chars().count()
    }

    /// The masked form of the value, as it would appear in a log.
    pub fn redacted(&self) -> String {
        redact_value(&self.inner)
    }
}

impl fmt::Debug for SensitiveValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "SensitiveValue({})", self.redacted())
    }
}

impl fmt::Display for SensitiveValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.redacted())
    }
}

/// Configurable redactor bundling a [`RedactionStyle`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Redactor {
    /// Style applied to every value this redactor masks.
    pub style: RedactionStyle,
}

impl Redactor {
    /// Create a redactor with the given style.
    pub fn new(style: RedactionStyle) -> Self {
        Redactor { style }
    }

    /// Mask a single value with this redactor's style.
    pub fn redact(&self, value: &str) -> String {
        redact_with_style(value, self.style)
    }

    /// Mask `value` only when `key` names a sensitive entry.
    pub fn redact_pair(&self, key: &str, value: &str) -> String {
        if is_sensitive_key(key) {
            self.redact(value)
        } else {
            value.to_string()
        }
    }
}

impl Default for Redactor {
    fn default() -> Self {
        Redactor {
            style: RedactionStyle::default(),
        }
    }
}

/// Mask a value with the default style: fully for short values, and
/// with a [`DEFAULT_VISIBLE_SUFFIX`]-character suffix for values of at
/// least [`MIN_LENGTH_FOR_SUFFIX`] characters. Empty stays empty.
pub fn redact_value(value: &str) -> String {
    let count = value.chars().count();
    if count == 0 {
        return String::new();
    }
    if count < MIN_LENGTH_FOR_SUFFIX {
        return REDACTED.to_string();
    }
    redact_with_style(value, RedactionStyle::default())
}

/// Mask a value with an explicit style.
///
/// If the visible portion requested would cover the whole value, the
/// value is masked fully instead: a style must never become a way to
/// print a secret in clear text. Empty input stays empty.
pub fn redact_with_style(value: &str, style: RedactionStyle) -> String {
    let chars: Vec<char> = value.chars().collect();
    if chars.is_empty() {
        return String::new();
    }
    match style {
        RedactionStyle::Full => REDACTED.to_string(),
        RedactionStyle::KeepSuffix(suffix) => {
            if suffix == 0 || suffix >= chars.len() {
                return REDACTED.to_string();
            }
            let tail: String = chars[chars.len() - suffix..].iter().collect();
            format!("{REDACTED}{tail}")
        }
        RedactionStyle::KeepPrefixSuffix { prefix, suffix } => {
            let visible = prefix.checked_add(suffix).unwrap_or(usize::MAX);
            if visible == 0 || visible >= chars.len() {
                return REDACTED.to_string();
            }
            let head: String = chars[..prefix].iter().collect();
            let tail: String = chars[chars.len() - suffix..].iter().collect();
            format!("{head}{REDACTED}{tail}")
        }
    }
}

/// Normalise one key character for sensitive-key comparison: ASCII
/// letters fold to lowercase and `-`, `.`, and space fold to `_`.
pub fn normalize_key_char(c: char) -> char {
    match c {
        '-' | '.' | ' ' => '_',
        other => other.to_ascii_lowercase(),
    }
}

/// Whether a configuration key names a sensitive value.
///
/// The key is normalised with [`normalize_key_char`], then compared
/// segment-wise against [`SENSITIVE_KEY_PARTS`]: `api_key`,
/// `BINANCE-API-KEY`, and `my.secret.value` match, while `author`
/// and `tokenizer` do not.
pub fn is_sensitive_key(key: &str) -> bool {
    let normalized: String = key.chars().map(normalize_key_char).collect();
    if normalized.is_empty() {
        return false;
    }
    for part in SENSITIVE_KEY_PARTS {
        if normalized == *part
            || normalized.starts_with(&format!("{part}_"))
            || normalized.ends_with(&format!("_{part}"))
            || normalized.contains(&format!("_{part}_"))
        {
            return true;
        }
    }
    false
}

/// Render one `key=value` pair, masking the value when the key is
/// sensitive and leaving it untouched otherwise.
pub fn redact_key_value(key: &str, value: &str) -> String {
    if is_sensitive_key(key) {
        format!("{key}={}", redact_value(value))
    } else {
        format!("{key}={value}")
    }
}

/// Mask the sensitive entries of a key/value list, preserving order
/// and leaving non-sensitive values exactly as given.
pub fn redact_pairs(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
    let mut shown = Vec::with_capacity(pairs.len());
    for (key, value) in pairs {
        let value = if is_sensitive_key(key) {
            redact_value(value)
        } else {
            value.to_string()
        };
        shown.push((key.to_string(), value));
    }
    shown
}

/// Scrub free-form text for sensitive `key=value` and `key: value`
/// patterns, replacing each value with [`REDACTED`].
///
/// Handles quoted values (`"password": "hunter2"`), URL query strings
/// (`?api_key=abc&symbol=BTCUSDT`), and authorization schemes
/// (`Authorization: Bearer abc` keeps the scheme, masks the token).
/// A sensitive word with no `=` or `:` after it is left alone, so
/// prose like "token expired" survives intact.
pub fn redact_text(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut i = 0usize;
    while i < bytes.len() {
        let matched = if is_word_boundary(bytes, i) {
            match_sensitive_key(input, i)
        } else {
            None
        };
        let next = match matched {
            Some(key_len) => redact_at(input, i, key_len, &mut out),
            None => None,
        };
        if let Some(next) = next {
            i = next;
            continue;
        }
        let ch = input[i..].chars().next().unwrap_or('\u{fffd}');
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

/// Scrub a URL: mask any `user:password@` userinfo password, then apply
/// [`redact_text`] so sensitive query parameters are masked too.
pub fn redact_url(url: &str) -> String {
    let mut scrubbed = url.to_string();
    if let Some(scheme_end) = url.find("://") {
        let authority_start = scheme_end + 3;
        let rest = &url[authority_start..];
        let userinfo = match (rest.find('@'), rest.find(':')) {
            (Some(at), Some(colon)) if colon < at => Some((at, colon)),
            _ => None,
        };
        if let Some((at, colon)) = userinfo {
            let mut built = String::with_capacity(url.len());
            built.push_str(&url[..authority_start + colon + 1]);
            built.push_str(REDACTED);
            built.push_str(&rest[at..]);
            scrubbed = built;
        }
    }
    redact_text(&scrubbed)
}

/// True when position `i` does not continue a word, so a key match
/// starting there is a whole word rather than part of a longer name.
pub fn is_word_boundary(bytes: &[u8], i: usize) -> bool {
    if i == 0 {
        return true;
    }
    let prev = bytes[i - 1];
    !(prev.is_ascii_alphanumeric() || prev == b'_' || prev == b'-')
}

/// Length of the sensitive key starting at byte index `i`, if one
/// starts there.
///
/// Matching is ASCII case-insensitive and requires the character after
/// the key to not extend the word. Non-ASCII text never matches and
/// never causes a slicing panic.
pub fn match_sensitive_key(input: &str, i: usize) -> Option<usize> {
    let rest = input.get(i..)?;
    for key in SENSITIVE_TEXT_KEYS {
        let candidate = match rest.get(..key.len()) {
            Some(candidate) => candidate,
            None => continue,
        };
        if !candidate.eq_ignore_ascii_case(key) {
            continue;
        }
        match rest.as_bytes().get(key.len()) {
            Some(&b) if b.is_ascii_alphanumeric() || b == b'_' || b == b'-' => continue,
            _ => return Some(key.len()),
        }
    }
    None
}

/// Try to redact a `key <sep> value` pattern starting at byte index `i`,
/// where the key is `key_len` bytes long.
///
/// On success the key, separator, and mask are appended to `out` and
/// the index just past the value is returned. Returns `None` when no
/// `=` or `:` follows the key, or the value is empty, leaving the
/// caller to copy the text verbatim.
pub fn redact_at(input: &str, i: usize, key_len: usize, out: &mut String) -> Option<usize> {
    let bytes = input.as_bytes();
    let key_end = i + key_len;
    let mut j = skip_spaces_and_quotes(bytes, key_end);
    if j >= bytes.len() || (bytes[j] != b'=' && bytes[j] != b':') {
        return None;
    }
    j += 1;
    j = skip_spaces(bytes, j);
    // Preserve an authorization scheme ("Bearer", "Basic") and mask
    // only the credential that follows it.
    let mut value_start = j;
    if input[i..key_end].eq_ignore_ascii_case("authorization") {
        if let Some(after_scheme) = skip_auth_scheme(input, j) {
            value_start = after_scheme;
        }
    }
    let (value_end, quoted) = scan_value(bytes, value_start);
    if value_end == value_start {
        return None;
    }
    out.push_str(&input[i..value_start]);
    if quoted {
        out.push(char::from(bytes[value_start]));
        out.push_str(REDACTED);
        out.push(char::from(bytes[value_start]));
        Some(value_end + 1)
    } else {
        out.push_str(REDACTED);
        Some(value_end)
    }
}

/// Advance past spaces, tabs, and one optional closing quote, as in
/// `"password" : value`.
pub fn skip_spaces_and_quotes(bytes: &[u8], mut j: usize) -> usize {
    j = skip_spaces(bytes, j);
    if j < bytes.len() && (bytes[j] == b'"' || bytes[j] == b'\'') {
        j += 1;
        j = skip_spaces(bytes, j);
    }
    j
}

/// Advance past spaces and tabs.
pub fn skip_spaces(bytes: &[u8], mut j: usize) -> usize {
    while j < bytes.len() && (bytes[j] == b' ' || bytes[j] == b'\t') {
        j += 1;
    }
    j
}

/// If a `Bearer`/`Basic` scheme word starts at byte index `j` followed
/// by spaces, return the index of the credential after it.
pub fn skip_auth_scheme(input: &str, j: usize) -> Option<usize> {
    let rest = input.get(j..)?;
    for scheme in ["bearer", "basic"] {
        let candidate = match rest.get(..scheme.len()) {
            Some(candidate) => candidate,
            None => continue,
        };
        if candidate.eq_ignore_ascii_case(scheme)
            && rest.as_bytes().get(scheme.len()) == Some(&b' ')
        {
            let after = skip_spaces(input.as_bytes(), j + scheme.len());
            if after < input.len() {
                return Some(after);
            }
        }
    }
    None
}

/// Find the end of the value starting at byte index `start`.
///
/// Quoted values run to the matching quote; the returned end index
/// then points at that closing quote and the flag is true. Bare
/// values run to the first delimiter (whitespace, `,`, `;`, `&`,
/// `]`, `}`, `)`). An unterminated quote runs to the end of input.
pub fn scan_value(bytes: &[u8], start: usize) -> (usize, bool) {
    if start >= bytes.len() {
        return (start, false);
    }
    let first = bytes[start];
    if first == b'"' || first == b'\'' {
        let mut j = start + 1;
        while j < bytes.len() && bytes[j] != first {
            j += 1;
        }
        if j < bytes.len() {
            return (j, true);
        }
        return (bytes.len(), false);
    }
    let mut j = start;
    while j < bytes.len() {
        let b = bytes[j];
        if b.is_ascii_whitespace() || matches!(b, b',' | b';' | b'&' | b']' | b'}' | b')') {
            break;
        }
        j += 1;
    }
    (j, false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_and_empty_values_are_fully_masked() {
        assert_eq!(redact_value(""), "");
        assert_eq!(redact_value("a"), REDACTED);
        assert_eq!(redact_value("hunter2"), REDACTED);
        assert_eq!(redact_value("12345678"), REDACTED);
    }

    #[test]
    fn long_values_keep_only_a_suffix() {
        let masked = redact_value("sk-live-abcdefghwxyz");
        assert_eq!(masked, "***wxyz");
        assert!(!masked.contains("abcdefgh"));
    }

    #[test]
    fn styles_never_reveal_the_whole_value() {
        assert_eq!(redact_with_style("abcdef", RedactionStyle::Full), "***");
        let keep_all = RedactionStyle::KeepSuffix(6);
        assert_eq!(redact_with_style("abcdef", keep_all), "***");
        let keep_none = RedactionStyle::KeepSuffix(0);
        assert_eq!(redact_with_style("abcdef", keep_none), "***");
        let ends = RedactionStyle::KeepPrefixSuffix {
            prefix: 2,
            suffix: 2,
        };
        assert_eq!(redact_with_style("abcdefgh", ends), "ab***gh");
        assert_eq!(redact_with_style("abcd", ends), "***");
        assert_eq!(redact_with_style("", ends), "");
    }

    #[test]
    fn sensitive_key_detection_is_segment_based() {
        assert!(is_sensitive_key("api_key"));
        assert!(is_sensitive_key("BINANCE-API-KEY"));
        assert!(is_sensitive_key("access_token"));
        assert!(is_sensitive_key("my.secret.value"));
        assert!(is_sensitive_key("password"));
        assert!(!is_sensitive_key("author"));
        assert!(!is_sensitive_key("tokenizer"));
        assert!(!is_sensitive_key("symbol"));
        assert!(!is_sensitive_key(""));
    }

    #[test]
    fn pairs_mask_only_sensitive_entries() {
        let pairs = [
            ("symbol", "BTCUSDT"),
            ("api_key", "abcdefghwxyz"),
            ("interval", "1m"),
        ];
        let shown = redact_pairs(&pairs);
        assert_eq!(shown[0], ("symbol".to_string(), "BTCUSDT".to_string()));
        assert_eq!(shown[1], ("api_key".to_string(), "***wxyz".to_string()));
        assert_eq!(shown[2], ("interval".to_string(), "1m".to_string()));
        assert_eq!(redact_key_value("symbol", "BTCUSDT"), "symbol=BTCUSDT");
        assert_eq!(redact_key_value("secret", "abcdefghwxyz"), "secret=***wxyz");
    }

    #[test]
    fn text_scrubbing_handles_common_shapes() {
        let line = "connecting api_key=abcdefghwxyz symbol=BTCUSDT";
        assert_eq!(redact_text(line), "connecting api_key=*** symbol=BTCUSDT");
        let json = "{\"password\": \"hunter2\", \"user\": \"op\"}";
        assert_eq!(
            redact_text(json),
            "{\"password\": \"***\", \"user\": \"op\"}"
        );
        let header = "Authorization: Bearer abcdefghwxyz";
        assert_eq!(redact_text(header), "Authorization: Bearer ***");
        let query = "GET /api?symbol=BTCUSDT&signature=deadbeefcafe HTTP/1.1";
        let expected = "GET /api?symbol=BTCUSDT&signature=*** HTTP/1.1";
        assert_eq!(redact_text(query), expected);
    }

    #[test]
    fn text_scrubbing_leaves_prose_and_unicode_alone() {
        assert_eq!(
            redact_text("token expired, retrying"),
            "token expired, retrying"
        );
        assert_eq!(redact_text(""), "");
        assert_eq!(redact_text("ключ secret=abc123def"), "ключ secret=***");
        assert_eq!(redact_text("secret="), "secret=");
    }

    #[test]
    fn url_scrubbing_masks_userinfo_and_query() {
        let url = "https://user:p4ssw0rdvalue@testnet.binance.vision/api?api_key=abc123";
        let expected = "https://user:***@testnet.binance.vision/api?api_key=***";
        assert_eq!(redact_url(url), expected);
        let plain = "https://testnet.binance.vision/api/v3/ping";
        assert_eq!(redact_url(plain), plain);
    }

    #[test]
    fn sensitive_value_never_prints_its_contents() {
        let secret = SensitiveValue::new("abcdefghwxyz");
        assert_eq!(format!("{secret}"), "***wxyz");
        assert_eq!(format!("{secret:?}"), "SensitiveValue(***wxyz)");
        assert_eq!(secret.expose(), "abcdefghwxyz");
        assert_eq!(secret.char_len(), 12);
        assert!(!secret.is_empty());
        assert!(SensitiveValue::new("").is_empty());
    }

    #[test]
    fn redactor_applies_its_style_by_key() {
        let redactor = Redactor::new(RedactionStyle::Full);
        assert_eq!(redactor.redact("abcdefghwxyz"), "***");
        assert_eq!(redactor.redact_pair("token", "abcdefghwxyz"), "***");
        assert_eq!(redactor.redact_pair("symbol", "BTCUSDT"), "BTCUSDT");
        assert_eq!(Redactor::default().redact("abcdefghwxyz"), "***wxyz");
    }
}
