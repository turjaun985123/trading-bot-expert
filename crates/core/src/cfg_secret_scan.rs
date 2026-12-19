//! Detection of secret-looking strings in configuration text.
//!
//! Trading Bot Expert is configured for Binance Spot testnet only and must
//! never carry API keys or other credentials in committed config files.
//! This module provides a small, dependency-free scanner that flags
//! secret-looking values in TOML, YAML, JSON, `.env`-style, or plain text
//! configuration before such text is logged, displayed, or committed.
//!
//! The scanner is heuristic: it recognises credential assignments
//! (`api_key = ...`, `password: ...`), bearer tokens, private-key headers,
//! AWS-style access key ids, passwords embedded in URLs, and long
//! hex / base64 / high-entropy tokens. Obvious placeholders such as
//! `changeme`, `your-api-key-here`, `${API_KEY}`, and `***` are ignored.
//! Findings never contain the secret itself, only a redacted preview, so a
//! finding is always safe to print in logs or error messages.

/// The category of a secret-looking value found in config text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SecretKind {
    /// An assignment to an API-key-like key, e.g. `api_key = "..."`.
    ApiKeyAssignment,
    /// An assignment to a password-like key, e.g. `password: "..."`.
    PasswordAssignment,
    /// An assignment to any other secret-like key, e.g. `client_secret`.
    SecretAssignment,
    /// An `Authorization: Bearer <token>` style token.
    BearerToken,
    /// A PEM private-key header line.
    PrivateKeyHeader,
    /// An AWS-style access key id (`AKIA...` / `ASIA...`).
    AwsAccessKeyId,
    /// A password embedded in a URL, e.g. `scheme://user:pass@host`.
    UrlCredentials,
    /// A long hexadecimal token, typical of API secrets and hashes.
    LongHexToken,
    /// A long base64-looking token.
    LongBase64Token,
    /// A long token with high Shannon entropy and mixed character classes.
    HighEntropyToken,
}

impl SecretKind {
    /// Returns a short, stable, lowercase name for this kind.
    pub fn as_str(&self) -> &'static str {
        match self {
            SecretKind::ApiKeyAssignment => "api_key_assignment",
            SecretKind::PasswordAssignment => "password_assignment",
            SecretKind::SecretAssignment => "secret_assignment",
            SecretKind::BearerToken => "bearer_token",
            SecretKind::PrivateKeyHeader => "private_key_header",
            SecretKind::AwsAccessKeyId => "aws_access_key_id",
            SecretKind::UrlCredentials => "url_credentials",
            SecretKind::LongHexToken => "long_hex_token",
            SecretKind::LongBase64Token => "long_base64_token",
            SecretKind::HighEntropyToken => "high_entropy_token",
        }
    }

    /// Returns a rough severity from 1 (weak signal) to 5 (certain secret).
    pub fn severity(&self) -> u8 {
        match self {
            SecretKind::PrivateKeyHeader => 5,
            SecretKind::AwsAccessKeyId => 5,
            SecretKind::ApiKeyAssignment => 4,
            SecretKind::PasswordAssignment => 4,
            SecretKind::SecretAssignment => 4,
            SecretKind::BearerToken => 4,
            SecretKind::UrlCredentials => 4,
            SecretKind::LongHexToken => 3,
            SecretKind::LongBase64Token => 3,
            SecretKind::HighEntropyToken => 2,
        }
    }
}

/// One secret-looking value found in config text.
///
/// The secret itself is never stored; `redacted_preview` is a fixed marker
/// and `value_len` only records how long the value was.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SecretFinding {
    /// One-based line number within the scanned text.
    pub line: usize,
    /// One-based character column where the value starts.
    pub column: usize,
    /// Category of the detected value.
    pub kind: SecretKind,
    /// Normalised config key for assignments, when one was identified.
    pub key_name: Option<String>,
    /// Fixed redaction marker; never contains any part of the secret.
    pub redacted_preview: String,
    /// Length of the detected value in characters.
    pub value_len: usize,
}

impl SecretFinding {
    /// Creates a finding, filling in the standard redacted preview.
    pub fn new(
        line: usize,
        column: usize,
        kind: SecretKind,
        key_name: Option<String>,
        value_len: usize,
    ) -> Self {
        SecretFinding {
            line,
            column,
            kind,
            key_name,
            redacted_preview: redacted_preview(),
            value_len,
        }
    }

    /// Returns a one-line, log-safe description of this finding.
    pub fn describe(&self) -> String {
        match &self.key_name {
            Some(key) => format!(
                "line {} column {}: {} for key `{}` ({} chars, {})",
                self.line,
                self.column,
                self.kind.as_str(),
                key,
                self.value_len,
                self.redacted_preview
            ),
            None => format!(
                "line {} column {}: {} ({} chars, {})",
                self.line,
                self.column,
                self.kind.as_str(),
                self.value_len,
                self.redacted_preview
            ),
        }
    }
}

/// Tunable thresholds for [`scan_config_text_with`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScanConfig {
    /// Minimum length for a standalone token to be considered secret-like.
    pub min_token_len: usize,
    /// Minimum Shannon entropy, in bits per byte, for high-entropy tokens.
    pub entropy_threshold: f64,
}

impl Default for ScanConfig {
    fn default() -> Self {
        ScanConfig {
            min_token_len: 32,
            entropy_threshold: 4.0,
        }
    }
}

impl ScanConfig {
    /// Creates a config with the given thresholds, clamped to sane ranges.
    pub fn new(min_token_len: usize, entropy_threshold: f64) -> Self {
        ScanConfig {
            min_token_len,
            entropy_threshold,
        }
        .normalized()
    }

    /// Returns this config with thresholds clamped to sane ranges.
    ///
    /// `min_token_len` is clamped to `8..=256`; `entropy_threshold` is
    /// clamped to `0.0..=8.0`, with `NaN` replaced by the default of 4.0.
    pub fn normalized(self) -> Self {
        let entropy = if self.entropy_threshold.is_nan() {
            4.0
        } else {
            self.entropy_threshold.clamp(0.0, 8.0)
        };
        ScanConfig {
            min_token_len: self.min_token_len.clamp(8, 256),
            entropy_threshold: entropy,
        }
    }
}

/// The result of scanning a whole config document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScanReport {
    /// All findings, in document order.
    pub findings: Vec<SecretFinding>,
    /// Number of lines that were scanned.
    pub lines_scanned: usize,
}

impl ScanReport {
    /// Returns `true` when no secret-looking values were found.
    pub fn is_clean(&self) -> bool {
        self.findings.is_empty()
    }

    /// Returns how many findings have the given kind.
    pub fn count_kind(&self, kind: SecretKind) -> usize {
        self.findings.iter().filter(|f| f.kind == kind).count()
    }

    /// Returns the highest severity among findings, or 0 when clean.
    pub fn max_severity(&self) -> u8 {
        self.findings
            .iter()
            .map(|f| f.kind.severity())
            .max()
            .unwrap_or(0)
    }
}

/// Returns the fixed redaction marker used in findings and redacted text.
pub fn redacted_preview() -> String {
    "***REDACTED***".to_string()
}

/// Returns `true` when `value` is an obvious placeholder, not a real secret.
///
/// Covers empty values, documentation placeholders (`changeme`,
/// `your-api-key-here`, `<insert-key>`), environment references
/// (`${API_KEY}`, `$API_KEY`, `env:API_KEY`), masks (`***`, `xxxx`), and
/// boolean / null literals.
pub fn is_placeholder_value(value: &str) -> bool {
    let trimmed = value.trim().trim_matches(|c| c == '"' || c == '\'');
    if trimmed.is_empty() {
        return true;
    }
    if trimmed.starts_with("${") && trimmed.ends_with('}') {
        return true;
    }
    if trimmed.starts_with('<') && trimmed.ends_with('>') {
        return true;
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("env:") || lower.starts_with("your-") || lower.starts_with("your_") {
        return true;
    }
    let env_ref = lower.strip_prefix('$').is_some_and(|rest| {
        !rest.is_empty() && rest.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
    });
    if env_ref {
        return true;
    }
    if trimmed.chars().all(|c| c == '*' || c == 'x' || c == 'X') {
        return true;
    }
    matches!(
        lower.as_str(),
        "changeme"
            | "change-me"
            | "example"
            | "placeholder"
            | "redacted"
            | "todo"
            | "none"
            | "null"
            | "true"
            | "false"
            | "test"
            | "testing"
            | "dummy"
            | "sample"
            | "n/a"
            | "not-set"
            | "unset"
    ) || lower.contains("example")
        || lower.contains("placeholder")
        || lower.contains("redacted")
}

/// Normalises a raw config key for comparison.
///
/// Lowercases, converts `-` to `_`, strips quotes and surrounding
/// punctuation, and keeps only the last dotted component, so
/// `"Binance.API-Key"` becomes `api_key`.
pub fn normalize_key(raw: &str) -> String {
    let cleaned: String = raw
        .trim()
        .trim_start_matches('#')
        .trim()
        .trim_matches(|c| c == '"' || c == '\'' || c == '`' || c == '[' || c == ']')
        .chars()
        .map(|c| {
            if c == '-' {
                '_'
            } else {
                c.to_ascii_lowercase()
            }
        })
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '.')
        .collect();
    match cleaned.rsplit('.').next() {
        Some(last) => last.to_string(),
        None => cleaned,
    }
}

/// Returns `true` when a normalised key name denotes a secret value.
///
/// Keys that merely reference a secret indirectly (`api_key_env`,
/// `password_file`, `token_type`, `public_key`, ...) return `false`.
pub fn is_secret_key(normalized_key: &str) -> bool {
    if normalized_key.is_empty() {
        return false;
    }
    let safe_suffixes = ["_env", "_file", "_path", "_url", "_type", "_name", "_hint"];
    if safe_suffixes
        .iter()
        .any(|suffix| normalized_key.ends_with(suffix))
    {
        return false;
    }
    if normalized_key.starts_with("public_") || normalized_key == "public_key" {
        return false;
    }
    normalized_key == "token"
        || normalized_key.ends_with("_token")
        || normalized_key.contains("api_key")
        || normalized_key.contains("apikey")
        || normalized_key.contains("secret")
        || normalized_key.contains("password")
        || normalized_key.contains("passwd")
        || normalized_key.contains("private_key")
        || normalized_key.contains("credential")
        || normalized_key == "auth"
}

/// Classifies the finding kind for a secret-like normalised key.
pub fn kind_for_key(normalized_key: &str) -> SecretKind {
    if normalized_key.contains("password") || normalized_key.contains("passwd") {
        SecretKind::PasswordAssignment
    } else if normalized_key.contains("api_key") || normalized_key.contains("apikey") {
        SecretKind::ApiKeyAssignment
    } else {
        SecretKind::SecretAssignment
    }
}

/// Returns the Shannon entropy of `token` in bits per byte (0.0 to 8.0).
///
/// Empty input returns 0.0. Hex text tops out near 4.0, random base64
/// near 6.0, and repeated characters near 0.0.
pub fn shannon_entropy_bits_per_char(token: &str) -> f64 {
    let bytes = token.as_bytes();
    if bytes.is_empty() {
        return 0.0;
    }
    let mut counts = [0usize; 256];
    for &byte in bytes {
        counts[byte as usize] = counts[byte as usize].saturating_add(1);
    }
    let total = bytes.len() as f64;
    let mut entropy = 0.0_f64;
    for &count in counts.iter() {
        if count > 0 {
            let p = count as f64 / total;
            entropy -= p * p.log2();
        }
    }
    entropy
}

/// Counts how many character classes appear in `token`.
///
/// Classes are lowercase, uppercase, digits, and everything else.
pub fn char_class_count(token: &str) -> usize {
    let mut lower = false;
    let mut upper = false;
    let mut digit = false;
    let mut other = false;
    for c in token.chars() {
        if c.is_ascii_lowercase() {
            lower = true;
        } else if c.is_ascii_uppercase() {
            upper = true;
        } else if c.is_ascii_digit() {
            digit = true;
        } else {
            other = true;
        }
    }
    [lower, upper, digit, other]
        .iter()
        .filter(|flag| **flag)
        .count()
}

/// Returns `true` when `token` is at least `min_len` hex characters.
pub fn looks_like_hex_token(token: &str, min_len: usize) -> bool {
    token.len() >= min_len
        && !token.is_empty()
        && token.chars().all(|c| c.is_ascii_hexdigit())
        && token.chars().any(|c| c.is_ascii_digit())
        && token.chars().any(|c| c.is_ascii_alphabetic())
}

/// Returns `true` when `token` looks like a long base64 string.
///
/// Requires the base64 alphabet (with optional `=` padding), at least
/// `min_len` characters, and a mix of cases plus a digit, which excludes
/// ordinary words and identifiers.
pub fn looks_like_base64_token(token: &str, min_len: usize) -> bool {
    if token.len() < min_len || token.is_empty() {
        return false;
    }
    let body = token.trim_end_matches('=');
    if body.is_empty() || token.len().saturating_sub(body.len()) > 2 {
        return false;
    }
    body.chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '+' || c == '/' || c == '-' || c == '_')
        && body.chars().any(|c| c.is_ascii_lowercase())
        && body.chars().any(|c| c.is_ascii_uppercase())
        && body.chars().any(|c| c.is_ascii_digit())
}

/// Classifies a standalone token, returning `None` when it looks benign.
///
/// Placeholders, URLs, and pure numbers are never classified as secrets.
pub fn classify_token(token: &str, config: &ScanConfig) -> Option<SecretKind> {
    let cfg = config.normalized();
    let trimmed = token
        .trim_matches(|c: char| matches!(c, '"' | '\'' | '`' | ',' | ';' | '.' | ':' | '(' | ')'));
    if trimmed.len() < cfg.min_token_len
        || is_placeholder_value(trimmed)
        || trimmed.contains("://")
        || trimmed.chars().all(|c| c.is_ascii_digit())
    {
        return None;
    }
    if looks_like_hex_token(trimmed, cfg.min_token_len) {
        return Some(SecretKind::LongHexToken);
    }
    if looks_like_base64_token(trimmed, cfg.min_token_len) {
        return Some(SecretKind::LongBase64Token);
    }
    if char_class_count(trimmed) >= 3
        && shannon_entropy_bits_per_char(trimmed) >= cfg.entropy_threshold
    {
        return Some(SecretKind::HighEntropyToken);
    }
    None
}

/// Extracts the value part of an assignment's right-hand side.
///
/// Strips surrounding quotes and trailing `,` / `;`. For unquoted values,
/// only the first whitespace-separated word is taken, so trailing comments
/// are not mistaken for part of the value.
pub fn extract_assignment_value(raw: &str) -> String {
    let trimmed = raw.trim().trim_end_matches(|c| c == ',' || c == ';');
    let trimmed = trimmed.trim();
    if trimmed.len() >= 2 {
        let first = trimmed.chars().next().unwrap_or(' ');
        let last = trimmed.chars().last().unwrap_or(' ');
        if (first == '"' || first == '\'' || first == '`') && first == last {
            return trimmed[1..trimmed.len() - 1].to_string();
        }
        let quoted_end = if first == '"' || first == '\'' || first == '`' {
            trimmed[1..].find(first)
        } else {
            None
        };
        if let Some(end) = quoted_end {
            return trimmed[1..1 + end].to_string();
        }
    }
    trimmed
        .split_whitespace()
        .next()
        .unwrap_or("")
        .trim_end_matches(|c| c == ',' || c == ';')
        .to_string()
}

/// Splits a config line into `(key, separator_index, raw_value)`.
///
/// The separator is the first `=` or `:` on the line. Returns `None` for
/// lines without a separator or with an empty key.
pub fn split_assignment(line: &str) -> Option<(String, usize, String)> {
    let sep = line.find(|c| c == '=' || c == ':')?;
    let key = normalize_key(&line[..sep]);
    if key.is_empty() {
        return None;
    }
    Some((key, sep, line[sep + 1..].to_string()))
}

/// Scans config text with the default [`ScanConfig`].
pub fn scan_config_text(text: &str) -> Vec<SecretFinding> {
    scan_config_text_with(text, &ScanConfig::default())
}

/// Returns `true` when the text contains any secret-looking value.
pub fn contains_secret_like(text: &str) -> bool {
    !scan_config_text(text).is_empty()
}

/// Scans config text and returns a full [`ScanReport`].
pub fn scan_report(text: &str, config: &ScanConfig) -> ScanReport {
    ScanReport {
        findings: scan_config_text_with(text, config),
        lines_scanned: text.lines().count(),
    }
}

/// Scans config text with explicit thresholds.
///
/// Findings are returned in document order and never contain the secret
/// values themselves. Empty or very short input simply yields no findings.
pub fn scan_config_text_with(text: &str, config: &ScanConfig) -> Vec<SecretFinding> {
    let cfg = config.normalized();
    let mut findings: Vec<SecretFinding> = Vec::new();
    for (index, line) in text.lines().enumerate() {
        let line_no = index.saturating_add(1);
        scan_line(line, line_no, &cfg, &mut findings);
    }
    findings
}

/// Scans a single line, appending any findings. Exposed for reuse and tests.
pub fn scan_line(
    line: &str,
    line_no: usize,
    config: &ScanConfig,
    findings: &mut Vec<SecretFinding>,
) {
    let cfg = config.normalized();
    let mut covered: Vec<(usize, usize)> = Vec::new();
    scan_private_key_header(line, line_no, findings, &mut covered);
    scan_assignment(line, line_no, findings, &mut covered);
    scan_bearer_token(line, line_no, findings, &mut covered);
    scan_aws_access_key(line, line_no, findings, &mut covered);
    scan_url_credentials(line, line_no, findings, &mut covered);
    scan_generic_tokens(line, line_no, &cfg, findings, &covered);
}

/// Returns the one-based character column of byte offset `byte_idx`.
pub fn column_of(line: &str, byte_idx: usize) -> usize {
    let clamped = byte_idx.min(line.len());
    let mut end = clamped;
    while end > 0 && !line.is_char_boundary(end) {
        end -= 1;
    }
    line[..end].chars().count().saturating_add(1)
}

/// Returns `true` when the byte range overlaps any covered range.
pub fn overlaps_covered(start: usize, end: usize, covered: &[(usize, usize)]) -> bool {
    covered
        .iter()
        .any(|&(cov_start, cov_end)| start < cov_end && cov_start < end)
}

/// Detects a PEM private-key header on a line.
pub fn scan_private_key_header(
    line: &str,
    line_no: usize,
    findings: &mut Vec<SecretFinding>,
    covered: &mut Vec<(usize, usize)>,
) {
    let upper = line.to_ascii_uppercase();
    if upper.contains("-----BEGIN") && upper.contains("PRIVATE KEY-----") {
        findings.push(SecretFinding::new(
            line_no,
            column_of(line, line.len().saturating_sub(line.trim_start().len())),
            SecretKind::PrivateKeyHeader,
            None,
            line.trim().chars().count(),
        ));
        covered.push((0, line.len()));
    }
}

/// Detects `secret_key = value` style assignments on a line.
pub fn scan_assignment(
    line: &str,
    line_no: usize,
    findings: &mut Vec<SecretFinding>,
    covered: &mut Vec<(usize, usize)>,
) {
    let Some((key, sep, raw_value)) = split_assignment(line) else {
        return;
    };
    if !is_secret_key(&key) {
        return;
    }
    let value = extract_assignment_value(&raw_value);
    let min_len = if kind_for_key(&key) == SecretKind::PasswordAssignment {
        4
    } else {
        8
    };
    if value.chars().count() < min_len || is_placeholder_value(&value) {
        return;
    }
    let start = line[sep + 1..]
        .find(&value)
        .map(|offset| sep + 1 + offset)
        .unwrap_or(sep + 1);
    let end = start.saturating_add(value.len());
    findings.push(SecretFinding::new(
        line_no,
        column_of(line, start),
        kind_for_key(&key),
        Some(key),
        value.chars().count(),
    ));
    covered.push((start, end));
}

/// Detects `Bearer <token>` credentials on a line.
pub fn scan_bearer_token(
    line: &str,
    line_no: usize,
    findings: &mut Vec<SecretFinding>,
    covered: &mut Vec<(usize, usize)>,
) {
    let lower = line.to_ascii_lowercase();
    let Some(pos) = lower.find("bearer ") else {
        return;
    };
    let rest = &line[pos + "bearer ".len()..];
    let token: String = rest
        .trim_start()
        .chars()
        .take_while(|c| {
            c.is_ascii_alphanumeric() || matches!(c, '-' | '.' | '_' | '~' | '+' | '/' | '=')
        })
        .collect();
    if token.chars().count() < 16 || is_placeholder_value(&token) {
        return;
    }
    let start = line.find(&token).unwrap_or(pos);
    let end = start.saturating_add(token.len());
    if overlaps_covered(start, end, covered) {
        return;
    }
    findings.push(SecretFinding::new(
        line_no,
        column_of(line, start),
        SecretKind::BearerToken,
        None,
        token.chars().count(),
    ));
    covered.push((start, end));
}

/// Detects AWS-style access key ids (`AKIA` / `ASIA` plus 16 characters).
pub fn scan_aws_access_key(
    line: &str,
    line_no: usize,
    findings: &mut Vec<SecretFinding>,
    covered: &mut Vec<(usize, usize)>,
) {
    let bytes = line.as_bytes();
    if bytes.len() < 20 {
        return;
    }
    for (start, window) in bytes.windows(20).enumerate() {
        let prefix = &window[..4];
        if prefix != b"AKIA" && prefix != b"ASIA" {
            continue;
        }
        let tail = &window[4..20];
        let valid = tail
            .iter()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit());
        if !valid || overlaps_covered(start, start + 20, covered) {
            continue;
        }
        findings.push(SecretFinding::new(
            line_no,
            column_of(line, start),
            SecretKind::AwsAccessKeyId,
            None,
            20,
        ));
        covered.push((start, start + 20));
    }
}

/// Detects passwords embedded in URLs, e.g. `scheme://user:pass@host`.
pub fn scan_url_credentials(
    line: &str,
    line_no: usize,
    findings: &mut Vec<SecretFinding>,
    covered: &mut Vec<(usize, usize)>,
) {
    let Some(scheme_end) = line.find("://") else {
        return;
    };
    let authority_start = scheme_end + 3;
    let authority = &line[authority_start..];
    let Some(at) = authority.find('@') else {
        return;
    };
    let userinfo = &authority[..at];
    let Some(colon) = userinfo.find(':') else {
        return;
    };
    let password = &userinfo[colon + 1..];
    if password.chars().count() < 4 || is_placeholder_value(password) {
        return;
    }
    let start = authority_start + colon + 1;
    let end = start.saturating_add(password.len());
    if overlaps_covered(start, end, covered) {
        return;
    }
    findings.push(SecretFinding::new(
        line_no,
        column_of(line, start),
        SecretKind::UrlCredentials,
        None,
        password.chars().count(),
    ));
    covered.push((start, end));
}

/// Detects long hex / base64 / high-entropy tokens anywhere on a line.
pub fn scan_generic_tokens(
    line: &str,
    line_no: usize,
    config: &ScanConfig,
    findings: &mut Vec<SecretFinding>,
    covered: &[(usize, usize)],
) {
    for (start, token) in tokenize_line(line) {
        let (candidate_start, candidate) = strip_assignment_prefix(start, &token);
        let Some(kind) = classify_token(&candidate, config) else {
            continue;
        };
        let end = candidate_start.saturating_add(candidate.len());
        if overlaps_covered(candidate_start, end, covered) {
            continue;
        }
        findings.push(SecretFinding::new(
            line_no,
            column_of(line, candidate_start),
            kind,
            None,
            candidate.chars().count(),
        ));
    }
}

/// Splits a line into `(byte_offset, token)` pairs.
///
/// Tokens are separated by whitespace, quotes, commas, semicolons, and
/// brackets; other punctuation stays inside the token so that base64 and
/// URL-like values survive intact.
pub fn tokenize_line(line: &str) -> Vec<(usize, String)> {
    let mut tokens: Vec<(usize, String)> = Vec::new();
    let mut current = String::new();
    let mut current_start = 0usize;
    for (idx, c) in line.char_indices() {
        let is_delimiter = c.is_whitespace()
            || matches!(
                c,
                '"' | '\'' | '`' | ',' | ';' | '[' | ']' | '{' | '}' | '(' | ')'
            );
        if is_delimiter {
            if !current.is_empty() {
                tokens.push((current_start, std::mem::take(&mut current)));
            }
        } else {
            if current.is_empty() {
                current_start = idx;
            }
            current.push(c);
        }
    }
    if !current.is_empty() {
        tokens.push((current_start, current));
    }
    tokens
}

/// Strips a leading `key=` or `key:` prefix from a token, if present.
///
/// Returns the adjusted byte offset and the remaining candidate value.
pub fn strip_assignment_prefix(start: usize, token: &str) -> (usize, String) {
    if token.contains("://") {
        return (start, token.to_string());
    }
    let stripped = token.rfind('=').and_then(|eq| {
        let (key_part, value_part) = token.split_at(eq);
        let value = &value_part[1..];
        let key_like = !key_part.is_empty()
            && key_part
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-' || c == '.');
        if key_like && !value.is_empty() {
            Some((start + eq + 1, value.to_string()))
        } else {
            None
        }
    });
    stripped.unwrap_or_else(|| (start, token.to_string()))
}

/// Returns a copy of the config text with secret-looking values redacted.
///
/// Line structure is preserved. Safe lines are returned unchanged, so the
/// output is suitable for logging or for showing a user what was removed.
pub fn redact_config_text(text: &str) -> String {
    let trailing_newline = text.ends_with('\n');
    let redacted: Vec<String> = text.lines().map(redact_line).collect();
    let mut out = redacted.join("\n");
    if trailing_newline && !out.is_empty() {
        out.push('\n');
    }
    out
}

/// Redacts secret-looking values on a single config line.
pub fn redact_line(line: &str) -> String {
    let upper = line.to_ascii_uppercase();
    if upper.contains("-----BEGIN") && upper.contains("PRIVATE KEY-----") {
        let indent_len = line.len().saturating_sub(line.trim_start().len());
        return format!("{}[REDACTED PRIVATE KEY LINE]", &line[..indent_len]);
    }
    if let Some(redacted) = redact_assignment_line(line) {
        return redacted;
    }
    let mut out = redact_url_credentials(line);
    out = redact_bearer_token(&out);
    redact_generic_tokens(&out)
}

/// Redacts a secret-key assignment line, or returns `None` if not one.
pub fn redact_assignment_line(line: &str) -> Option<String> {
    let (key, sep, raw_value) = split_assignment(line)?;
    if !is_secret_key(&key) {
        return None;
    }
    let value = extract_assignment_value(&raw_value);
    if value.is_empty() || is_placeholder_value(&value) {
        return None;
    }
    let raw_trimmed = raw_value.trim();
    let quoted = raw_trimmed.starts_with('"') || raw_trimmed.starts_with('\'');
    let trailing_comma = raw_trimmed.ends_with(',');
    let marker = redacted_preview();
    let rendered = if quoted {
        format!("\"{marker}\"")
    } else {
        marker
    };
    let comma = if trailing_comma { "," } else { "" };
    Some(format!("{} {rendered}{comma}", &line[..=sep]))
}

/// Replaces the password in a `scheme://user:pass@host` URL with a marker.
pub fn redact_url_credentials(line: &str) -> String {
    let Some(scheme_end) = line.find("://") else {
        return line.to_string();
    };
    let authority_start = scheme_end + 3;
    let authority = &line[authority_start..];
    let Some(at) = authority.find('@') else {
        return line.to_string();
    };
    let userinfo = &authority[..at];
    let Some(colon) = userinfo.find(':') else {
        return line.to_string();
    };
    let password = &userinfo[colon + 1..];
    if password.is_empty() || is_placeholder_value(password) {
        return line.to_string();
    }
    let start = authority_start + colon + 1;
    let end = start.saturating_add(password.len());
    format!("{}{}{}", &line[..start], redacted_preview(), &line[end..])
}

/// Replaces a `Bearer <token>` credential with a redaction marker.
pub fn redact_bearer_token(line: &str) -> String {
    let lower = line.to_ascii_lowercase();
    let Some(pos) = lower.find("bearer ") else {
        return line.to_string();
    };
    let rest = &line[pos + "bearer ".len()..];
    let token: String = rest
        .trim_start()
        .chars()
        .take_while(|c| {
            c.is_ascii_alphanumeric() || matches!(c, '-' | '.' | '_' | '~' | '+' | '/' | '=')
        })
        .collect();
    if token.chars().count() < 16 || is_placeholder_value(&token) {
        return line.to_string();
    }
    line.replacen(&token, &redacted_preview(), 1)
}

/// Replaces long hex / base64 / high-entropy tokens with a marker.
pub fn redact_generic_tokens(line: &str) -> String {
    let config = ScanConfig::default();
    let mut out = line.to_string();
    for (_, token) in tokenize_line(line) {
        let (_, candidate) = strip_assignment_prefix(0, &token);
        if classify_token(&candidate, &config).is_some() {
            out = out.replacen(&candidate, &redacted_preview(), 1);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_api_key_and_password_assignments() {
        let text = "symbol = \"BTCUSDT\"\n\
                    api_key = \"fakevalue1234567890abcdef\"\n\
                    password: hunter2fake\n";
        let findings = scan_config_text(text);
        assert_eq!(findings.len(), 2);
        assert_eq!(findings[0].kind, SecretKind::ApiKeyAssignment);
        assert_eq!(findings[0].line, 2);
        assert_eq!(findings[0].key_name.as_deref(), Some("api_key"));
        assert_eq!(findings[1].kind, SecretKind::PasswordAssignment);
        assert_eq!(findings[1].line, 3);
        for finding in &findings {
            assert_eq!(finding.redacted_preview, "***REDACTED***");
            assert!(!finding.describe().contains("fakevalue"));
            assert!(!finding.describe().contains("hunter2fake"));
        }
    }

    #[test]
    fn ignores_placeholders_env_refs_and_testnet_config() {
        let text = "base_url = \"https://testnet.binance.vision\"\n\
                    api_key = \"your-api-key-here\"\n\
                    api_secret = \"${BINANCE_API_SECRET}\"\n\
                    password = \"changeme\"\n\
                    api_key_env = \"BINANCE_API_KEY\"\n\
                    token_type = \"bearer\"\n\
                    public_key = \"fakevalue1234567890abcdef\"\n";
        assert!(scan_config_text(text).is_empty());
        assert!(!contains_secret_like(text));
        assert!(is_placeholder_value("<insert-key>"));
        assert!(is_placeholder_value("***"));
        assert!(!is_placeholder_value("fakevalue1234567890"));
    }

    #[test]
    fn detects_bearer_aws_private_key_and_url_password() {
        let text = "Authorization: Bearer fakeToken1234567890abcd\n\
                    aws_id = \"AKIAFAKEFAKEFAKEFAKE\"\n\
                    -----BEGIN PRIVATE KEY-----\n\
                    proxy = \"https://user:fakepass123@example.invalid:8443\"\n";
        let report = scan_report(text, &ScanConfig::default());
        assert!(!report.is_clean());
        assert_eq!(report.lines_scanned, 4);
        assert_eq!(report.count_kind(SecretKind::BearerToken), 1);
        assert_eq!(report.count_kind(SecretKind::AwsAccessKeyId), 1);
        assert_eq!(report.count_kind(SecretKind::PrivateKeyHeader), 1);
        assert_eq!(report.count_kind(SecretKind::UrlCredentials), 1);
        assert_eq!(report.max_severity(), 5);
    }

    #[test]
    fn detects_long_hex_and_base64_tokens() {
        let hex = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
        let text = format!("note = {hex}\n");
        let findings = scan_config_text(&text);
        assert_eq!(findings.len(), 1);
        assert_eq!(findings[0].kind, SecretKind::LongHexToken);

        let config = ScanConfig::default();
        assert_eq!(
            classify_token("aB3dEf7HiJkLmNoPqRsTuVwXyZ0123456789", &config),
            Some(SecretKind::LongBase64Token)
        );
        assert_eq!(classify_token("BTCUSDT", &config), None);
        assert_eq!(classify_token("", &config), None);
    }

    #[test]
    fn redacts_values_but_keeps_structure() {
        let text = "api_key = \"fakevalue1234567890abcdef\"\n\
                    symbol = \"BTCUSDT\"\n\
                    Authorization: Bearer fakeToken1234567890abcd\n";
        let redacted = redact_config_text(text);
        assert!(!redacted.contains("fakevalue1234567890abcdef"));
        assert!(!redacted.contains("fakeToken1234567890abcd"));
        assert!(redacted.contains("api_key = \"***REDACTED***\""));
        assert!(redacted.contains("symbol = \"BTCUSDT\""));
        assert!(redacted.ends_with('\n'));
        assert!(scan_config_text(&redacted).is_empty());
    }

    #[test]
    fn entropy_and_helpers_handle_empty_and_short_input() {
        assert!(shannon_entropy_bits_per_char("").abs() < f64::EPSILON);
        assert!(shannon_entropy_bits_per_char("aaaa").abs() < f64::EPSILON);
        assert!(shannon_entropy_bits_per_char("abcd") > 1.9);
        assert_eq!(char_class_count("aA1!"), 4);
        assert_eq!(char_class_count(""), 0);
        assert!(scan_config_text("").is_empty());
        assert!(scan_config_text("x").is_empty());
        assert_eq!(redact_config_text(""), "");
        assert_eq!(normalize_key("\"Binance.API-Key\""), "api_key");
        assert!(is_secret_key("client_secret"));
        assert!(!is_secret_key("api_key_env"));
        assert_eq!(ScanConfig::new(1, f64::NAN).min_token_len, 8);
        assert!((ScanConfig::new(32, f64::NAN).entropy_threshold - 4.0).abs() < f64::EPSILON);
    }
}
