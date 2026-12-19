//! A small, dependency-free `key = value` configuration file parser.
//!
//! The format is intentionally conservative for a trading-bot CLI:
//!
//! ```text
//! # a comment (';' also starts a comment)
//! symbol = BTCUSDT
//! dry_run = true
//! max_position = 0.25
//! symbols = BTCUSDT, ETHUSDT, SOLUSDT
//!
//! [risk]
//! max_drawdown_pct = 5.0   # stored as "risk.max_drawdown_pct"
//! ```
//!
//! Rules:
//! * Blank lines and full-line comments are ignored.
//! * Inline comments start with `#` or `;` when preceded by whitespace and
//!   not inside quotes.
//! * Keys may contain ASCII letters, digits, `_`, `-`, and `.`, and must not
//!   start or end with `.` or contain `..`.
//! * `[section]` prefixes subsequent keys with `section.`.
//! * Values may be unquoted, single-quoted (literal), or double-quoted
//!   (supporting `\n`, `\t`, `\\`, and `\"` escapes).
//! * Duplicate keys are an error, so a typo cannot silently override a
//!   risk limit defined earlier in the file.
//! * No secrets belong in this format; the parser performs no I/O and no
//!   network access, it only parses text handed to it.

use std::fmt;

/// Errors produced while parsing or reading a configuration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConfigError {
    /// A non-comment line had no `=` separator (1-based line number).
    MissingEquals {
        /// 1-based line number of the offending line.
        line: usize,
    },
    /// The key before `=` was empty.
    EmptyKey {
        /// 1-based line number of the offending line.
        line: usize,
    },
    /// The key contained characters outside the allowed set.
    InvalidKey {
        /// 1-based line number of the offending line.
        line: usize,
        /// The rejected key text.
        key: String,
    },
    /// A `[section]` header was malformed.
    InvalidSection {
        /// 1-based line number of the offending line.
        line: usize,
        /// The rejected section text.
        section: String,
    },
    /// A quoted value was not closed on the same line.
    UnterminatedQuote {
        /// 1-based line number of the offending line.
        line: usize,
    },
    /// The same key was defined twice.
    DuplicateKey {
        /// 1-based line number of the second definition.
        line: usize,
        /// The duplicated key.
        key: String,
    },
    /// A required key was not present.
    MissingKey {
        /// The key that was looked up.
        key: String,
    },
    /// A value could not be interpreted as the requested type.
    InvalidValue {
        /// The key whose value failed to parse.
        key: String,
        /// The raw value text.
        value: String,
        /// Human-readable name of the expected type.
        expected: &'static str,
    },
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ConfigError::MissingEquals { line } => {
                write!(f, "line {line}: expected 'key = value'")
            }
            ConfigError::EmptyKey { line } => write!(f, "line {line}: empty key"),
            ConfigError::InvalidKey { line, key } => {
                write!(f, "line {line}: invalid key '{key}'")
            }
            ConfigError::InvalidSection { line, section } => {
                write!(f, "line {line}: invalid section '[{section}]'")
            }
            ConfigError::UnterminatedQuote { line } => {
                write!(f, "line {line}: unterminated quoted value")
            }
            ConfigError::DuplicateKey { line, key } => {
                write!(f, "line {line}: duplicate key '{key}'")
            }
            ConfigError::MissingKey { key } => write!(f, "missing required key '{key}'"),
            ConfigError::InvalidValue {
                key,
                value,
                expected,
            } => write!(f, "key '{key}': value '{value}' is not a valid {expected}"),
        }
    }
}

impl std::error::Error for ConfigError {}

/// Returns `true` when `key` is a syntactically valid configuration key.
pub fn is_valid_key(key: &str) -> bool {
    if key.is_empty() || key.starts_with('.') || key.ends_with('.') || key.contains("..") {
        return false;
    }
    key.chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-' || c == '.')
}

/// Removes an inline comment (`#` or `;` preceded by whitespace) that is
/// not inside single or double quotes. The result is not trimmed.
pub fn strip_inline_comment(text: &str) -> &str {
    let bytes = text.as_bytes();
    let mut in_single = false;
    let mut in_double = false;
    let mut escaped = false;
    for (i, &b) in bytes.iter().enumerate() {
        if escaped {
            escaped = false;
            continue;
        }
        match b {
            b'\\' if in_double => escaped = true,
            b'\'' if !in_double => in_single = !in_single,
            b'"' if !in_single => in_double = !in_double,
            b'#' | b';'
                if !in_single
                    && !in_double
                    && (i == 0 || bytes[i - 1].is_ascii_whitespace()) =>
            {
                return &text[..i];
            }
            _ => {}
        }
    }
    text
}

/// Interprets a raw value: trims whitespace, unwraps matching quotes, and
/// expands escapes inside double quotes. `line` is used for error reports.
pub fn parse_value(raw: &str, line: usize) -> Result<String, ConfigError> {
    let value = raw.trim();
    if value.len() >= 2 {
        let first = value.as_bytes()[0];
        let last = value.as_bytes()[value.len() - 1];
        if first == b'\'' && last == b'\'' {
            return Ok(value[1..value.len() - 1].to_string());
        }
        if first == b'"' && last == b'"' {
            return Ok(unescape_double_quoted(&value[1..value.len() - 1]));
        }
    }
    if value.starts_with('"') || value.starts_with('\'') {
        return Err(ConfigError::UnterminatedQuote { line });
    }
    Ok(value.to_string())
}

/// Expands `\n`, `\t`, `\\`, and `\"`; any other escaped character is kept
/// literally without its backslash.
pub fn unescape_double_quoted(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('\\') => out.push('\\'),
            Some('"') => out.push('"'),
            Some(other) => out.push(other),
            None => out.push('\\'),
        }
    }
    out
}

/// A parsed configuration: ordered key/value pairs with typed accessors.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Config {
    /// Entries in the order they appeared in the source text.
    pub entries: Vec<(String, String)>,
}

impl Config {
    /// Creates an empty configuration.
    pub fn new() -> Self {
        Config {
            entries: Vec::new(),
        }
    }

    /// Parses configuration text. Empty or comment-only input yields an
    /// empty configuration rather than an error.
    pub fn parse(text: &str) -> Result<Self, ConfigError> {
        let mut config = Config::new();
        let mut section: Option<String> = None;
        for (index, raw_line) in text.lines().enumerate() {
            let line = index + 1;
            let trimmed = raw_line.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with(';') {
                continue;
            }
            if let Some(rest) = trimmed.strip_prefix('[') {
                let name = match rest.strip_suffix(']') {
                    Some(name) => name.trim(),
                    None => {
                        return Err(ConfigError::InvalidSection {
                            line,
                            section: rest.trim().to_string(),
                        });
                    }
                };
                if !is_valid_key(name) {
                    return Err(ConfigError::InvalidSection {
                        line,
                        section: name.to_string(),
                    });
                }
                section = Some(name.to_string());
                continue;
            }
            let body = strip_inline_comment(trimmed).trim();
            if body.is_empty() {
                continue;
            }
            let (raw_key, raw_value) = match body.split_once('=') {
                Some(pair) => pair,
                None => return Err(ConfigError::MissingEquals { line }),
            };
            let key = raw_key.trim();
            if key.is_empty() {
                return Err(ConfigError::EmptyKey { line });
            }
            if !is_valid_key(key) {
                return Err(ConfigError::InvalidKey {
                    line,
                    key: key.to_string(),
                });
            }
            let full_key = match &section {
                Some(name) => format!("{name}.{key}"),
                None => key.to_string(),
            };
            if config.contains(&full_key) {
                return Err(ConfigError::DuplicateKey {
                    line,
                    key: full_key,
                });
            }
            let value = parse_value(raw_value, line)?;
            config.entries.push((full_key, value));
        }
        Ok(config)
    }

    /// Number of entries.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// `true` when there are no entries.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// `true` when `key` is present.
    pub fn contains(&self, key: &str) -> bool {
        self.entries.iter().any(|(k, _)| k == key)
    }

    /// All keys, in source order.
    pub fn keys(&self) -> Vec<&str> {
        self.entries.iter().map(|(k, _)| k.as_str()).collect()
    }

    /// Raw string value for `key`, if present.
    pub fn get(&self, key: &str) -> Option<&str> {
        self.entries
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    }

    /// Raw string value for `key`, or `default` when absent.
    pub fn get_or<'a>(&'a self, key: &str, default: &'a str) -> &'a str {
        self.get(key).unwrap_or(default)
    }

    /// Raw string value for `key`, or a [`ConfigError::MissingKey`] error.
    pub fn require(&self, key: &str) -> Result<&str, ConfigError> {
        self.get(key).ok_or_else(|| ConfigError::MissingKey {
            key: key.to_string(),
        })
    }

    /// Boolean value for `key`. Accepts `true/false`, `yes/no`, `on/off`,
    /// and `1/0` (case-insensitive). `Ok(None)` when the key is absent.
    pub fn get_bool(&self, key: &str) -> Result<Option<bool>, ConfigError> {
        match self.get(key) {
            None => Ok(None),
            Some(raw) => parse_bool(raw)
                .map(Some)
                .ok_or_else(|| ConfigError::InvalidValue {
                    key: key.to_string(),
                    value: raw.to_string(),
                    expected: "boolean",
                }),
        }
    }

    /// Boolean value for `key`, or `default` when absent.
    pub fn get_bool_or(&self, key: &str, default: bool) -> Result<bool, ConfigError> {
        Ok(self.get_bool(key)?.unwrap_or(default))
    }

    /// Signed integer value for `key`; `Ok(None)` when absent.
    pub fn get_i64(&self, key: &str) -> Result<Option<i64>, ConfigError> {
        match self.get(key) {
            None => Ok(None),
            Some(raw) => {
                raw.trim()
                    .parse::<i64>()
                    .map(Some)
                    .map_err(|_| ConfigError::InvalidValue {
                        key: key.to_string(),
                        value: raw.to_string(),
                        expected: "integer",
                    })
            }
        }
    }

    /// Signed integer value for `key`, or `default` when absent.
    pub fn get_i64_or(&self, key: &str, default: i64) -> Result<i64, ConfigError> {
        Ok(self.get_i64(key)?.unwrap_or(default))
    }

    /// Unsigned integer value for `key`; `Ok(None)` when absent.
    pub fn get_u64(&self, key: &str) -> Result<Option<u64>, ConfigError> {
        match self.get(key) {
            None => Ok(None),
            Some(raw) => {
                raw.trim()
                    .parse::<u64>()
                    .map(Some)
                    .map_err(|_| ConfigError::InvalidValue {
                        key: key.to_string(),
                        value: raw.to_string(),
                        expected: "unsigned integer",
                    })
            }
        }
    }

    /// Unsigned integer value for `key`, or `default` when absent.
    pub fn get_u64_or(&self, key: &str, default: u64) -> Result<u64, ConfigError> {
        Ok(self.get_u64(key)?.unwrap_or(default))
    }

    /// Floating-point value for `key`; `Ok(None)` when absent. Non-finite
    /// values (`inf`, `NaN`) are rejected so they cannot reach risk math.
    pub fn get_f64(&self, key: &str) -> Result<Option<f64>, ConfigError> {
        match self.get(key) {
            None => Ok(None),
            Some(raw) => {
                let parsed = raw.trim().parse::<f64>().ok().filter(|v| v.is_finite());
                parsed.map(Some).ok_or_else(|| ConfigError::InvalidValue {
                    key: key.to_string(),
                    value: raw.to_string(),
                    expected: "finite number",
                })
            }
        }
    }

    /// Floating-point value for `key`, or `default` when absent.
    pub fn get_f64_or(&self, key: &str, default: f64) -> Result<f64, ConfigError> {
        Ok(self.get_f64(key)?.unwrap_or(default))
    }

    /// Comma-separated list value for `key`, items trimmed and empty items
    /// dropped. An absent key yields an empty list.
    pub fn get_list(&self, key: &str) -> Vec<String> {
        match self.get(key) {
            None => Vec::new(),
            Some(raw) => raw
                .split(',')
                .map(|item| item.trim().to_string())
                .filter(|item| !item.is_empty())
                .collect(),
        }
    }

    /// Keys that start with `prefix.` (the prefix is stripped), in order.
    /// Useful for reading one `[section]` back out of a flat config.
    pub fn section_keys(&self, prefix: &str) -> Vec<String> {
        let dotted = format!("{prefix}.");
        self.entries
            .iter()
            .filter_map(|(k, _)| k.strip_prefix(&dotted).map(|rest| rest.to_string()))
            .collect()
    }
}

impl fmt::Display for Config {
    /// Renders one `key = value` line per entry, in source order.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (key, value) in &self.entries {
            writeln!(f, "{key} = {value}")?;
        }
        Ok(())
    }
}

/// Parses a boolean word; `None` for anything unrecognized.
pub fn parse_bool(raw: &str) -> Option<bool> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "true" | "yes" | "on" | "1" => Some(true),
        "false" | "no" | "off" | "0" => Some(false),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_basic_pairs_comments_and_sections() {
        let text = "\
# trading bot config
symbol = BTCUSDT
dry_run = true   ; paper trading only

[risk]
max_drawdown_pct = 5.0
";
        let config = Config::parse(text).expect("valid config");
        assert_eq!(config.len(), 3);
        assert_eq!(config.get("symbol"), Some("BTCUSDT"));
        assert_eq!(config.get_bool("dry_run"), Ok(Some(true)));
        let drawdown = config
            .get_f64("risk.max_drawdown_pct")
            .expect("float")
            .expect("present");
        assert!((drawdown - 5.0).abs() < f64::EPSILON);
        assert_eq!(config.section_keys("risk"), vec!["max_drawdown_pct"]);
        assert_eq!(config.get_or("missing", "fallback"), "fallback");
    }

    #[test]
    fn quoted_values_keep_hashes_and_expand_escapes() {
        let text = "label = \"a # not a comment\\nline\"\npath = 'C:\\\\tmp # x'\n";
        let config = Config::parse(text).expect("valid config");
        assert_eq!(config.get("label"), Some("a # not a comment\nline"));
        assert_eq!(config.get("path"), Some("C:\\\\tmp # x"));
    }

    #[test]
    fn empty_and_comment_only_input_is_empty_not_error() {
        assert!(Config::parse("").expect("empty").is_empty());
        assert!(Config::parse("\n# only\n; comments\n")
            .expect("comments")
            .is_empty());
        let config = Config::parse("").expect("empty");
        assert_eq!(config.get_bool_or("dry_run", true), Ok(true));
        assert_eq!(config.get_u64_or("retries", 3), Ok(3));
        assert!(config.get_list("symbols").is_empty());
        assert!(matches!(
            config.require("symbol"),
            Err(ConfigError::MissingKey { .. })
        ));
    }

    #[test]
    fn malformed_lines_report_line_numbers() {
        assert_eq!(
            Config::parse("ok = 1\nno separator here\n"),
            Err(ConfigError::MissingEquals { line: 2 })
        );
        assert_eq!(
            Config::parse("= value\n"),
            Err(ConfigError::EmptyKey { line: 1 })
        );
        assert!(matches!(
            Config::parse("bad key! = 1\n"),
            Err(ConfigError::InvalidKey { line: 1, .. })
        ));
        assert_eq!(
            Config::parse("label = \"unterminated\n"),
            Err(ConfigError::UnterminatedQuote { line: 1 })
        );
        assert!(matches!(
            Config::parse("[bad section\n"),
            Err(ConfigError::InvalidSection { line: 1, .. })
        ));
    }

    #[test]
    fn duplicate_keys_are_rejected() {
        let err = Config::parse("limit = 1\nlimit = 2\n").expect_err("duplicate");
        assert_eq!(
            err,
            ConfigError::DuplicateKey {
                line: 2,
                key: "limit".to_string(),
            }
        );
        // The same name in different sections is not a duplicate.
        let ok = Config::parse("[a]\nlimit = 1\n[b]\nlimit = 2\n").expect("sections");
        assert_eq!(ok.get_i64("a.limit"), Ok(Some(1)));
        assert_eq!(ok.get_i64("b.limit"), Ok(Some(2)));
    }

    #[test]
    fn typed_getters_and_lists() {
        let text = concat!(
            "count = -7\nretries = 4\nratio = 0.25\n",
            "symbols = BTCUSDT, ETHUSDT,, SOLUSDT \nenabled = off\n"
        );
        let config = Config::parse(text).expect("valid config");
        assert_eq!(config.get_i64("count"), Ok(Some(-7)));
        assert_eq!(config.get_u64("retries"), Ok(Some(4)));
        let ratio = config.get_f64_or("ratio", 1.0).expect("ratio");
        assert!((ratio - 0.25).abs() < f64::EPSILON);
        assert_eq!(
            config.get_list("symbols"),
            vec!["BTCUSDT", "ETHUSDT", "SOLUSDT"]
        );
        assert_eq!(config.get_bool("enabled"), Ok(Some(false)));
        assert_eq!(config.keys().len(), 5);
        assert!(config.contains("count"));
        assert!(config.to_string().contains("count = -7"));
    }

    #[test]
    fn invalid_typed_values_are_errors_not_panics() {
        let config = Config::parse("count = many\nratio = inf\nflag = maybe\n")
            .expect("syntactically valid");
        assert!(matches!(
            config.get_i64("count"),
            Err(ConfigError::InvalidValue { .. })
        ));
        assert!(matches!(
            config.get_f64("ratio"),
            Err(ConfigError::InvalidValue { .. })
        ));
        assert!(matches!(
            config.get_bool("flag"),
            Err(ConfigError::InvalidValue { .. })
        ));
        assert!(!is_valid_key(""));
        assert!(!is_valid_key(".leading"));
        assert!(!is_valid_key("a..b"));
        assert!(is_valid_key("risk.max-drawdown_pct"));
    }
}
