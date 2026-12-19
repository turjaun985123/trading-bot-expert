//! Key=value output formatting helpers with stable ordering.
//!
//! This module renders small, deterministic `key=value` reports for the
//! command line interface: strategy status lines, backtest summaries, and
//! similar operator-facing output where the same inputs must always produce
//! byte-identical text. Pairs keep their insertion order unless the caller
//! explicitly asks for key sorting, and that sort is stable, so pairs with
//! equal keys never swap places. Values that would be ambiguous (spaces,
//! `=`, quotes, newlines, empty text) are quoted and escaped so the output
//! can be read back with [`parse_pairs`].
//!
//! The module is pure logic: no file or network I/O, no external crates,
//! and no panics on empty or malformed input.

use std::collections::BTreeMap;

/// What [`KvBuilder::push`] does when a key is pushed more than once.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DuplicatePolicy {
    /// Replace the existing value in place, keeping its original position
    /// in the output order. This is the default.
    #[default]
    Replace,
    /// Keep the first value and ignore later pushes of the same key.
    KeepFirst,
    /// Keep every pair, including repeated keys, in push order.
    KeepAll,
}

/// The order pairs are rendered in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SortOrder {
    /// The order pairs were inserted. This is the default.
    #[default]
    Insertion,
    /// Ascending by key; equal keys keep their insertion order (stable).
    KeyAscending,
    /// Descending by key; equal keys keep their insertion order (stable).
    KeyDescending,
}

/// How values are quoted when rendered.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum QuoteStyle {
    /// Quote only values that need it (see [`needs_quoting`]). Default.
    #[default]
    Auto,
    /// Always wrap values in double quotes, escaping as needed.
    Always,
    /// Never quote. Control characters are still escaped to `\n`-style
    /// sequences so one pair never spans multiple lines, but spaces and
    /// `=` signs are left as-is and the output may not parse back.
    Never,
}

/// Rendering options for [`format_pairs`] and [`KvBuilder::render`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FormatOptions {
    /// Text between a key and its value. Defaults to `"="`.
    pub key_value_separator: String,
    /// Text between pairs. Defaults to `"\n"` (one pair per line).
    pub pair_separator: String,
    /// Quoting behaviour for values.
    pub quote_style: QuoteStyle,
    /// Pair ordering.
    pub sort_order: SortOrder,
    /// Pad keys with spaces so all separators line up in a column.
    pub align_keys: bool,
    /// Append the pair separator after the last pair as well.
    pub trailing_separator: bool,
}

impl Default for FormatOptions {
    fn default() -> Self {
        Self {
            key_value_separator: "=".to_string(),
            pair_separator: "\n".to_string(),
            quote_style: QuoteStyle::Auto,
            sort_order: SortOrder::Insertion,
            align_keys: false,
            trailing_separator: false,
        }
    }
}

impl FormatOptions {
    /// The default options: one `key=value` pair per line, insertion order.
    pub fn new() -> Self {
        Self::default()
    }

    /// Options for a single-line report: pairs separated by one space.
    pub fn single_line() -> Self {
        Self {
            pair_separator: " ".to_string(),
            ..Self::default()
        }
    }

    /// Returns a copy with a different key/value separator, e.g. `": "`.
    pub fn with_key_value_separator(mut self, separator: impl Into<String>) -> Self {
        self.key_value_separator = separator.into();
        self
    }

    /// Returns a copy with a different pair separator.
    pub fn with_pair_separator(mut self, separator: impl Into<String>) -> Self {
        self.pair_separator = separator.into();
        self
    }

    /// Returns a copy with a different quoting style.
    pub fn with_quote_style(mut self, style: QuoteStyle) -> Self {
        self.quote_style = style;
        self
    }

    /// Returns a copy with a different pair ordering.
    pub fn with_sort_order(mut self, order: SortOrder) -> Self {
        self.sort_order = order;
        self
    }

    /// Returns a copy with key alignment switched on or off.
    pub fn with_align_keys(mut self, align: bool) -> Self {
        self.align_keys = align;
        self
    }

    /// Returns a copy with the trailing separator switched on or off.
    pub fn with_trailing_separator(mut self, trailing: bool) -> Self {
        self.trailing_separator = trailing;
        self
    }
}

/// One `key=value` pair. The key is stored already sanitized (see
/// [`sanitize_key`]); the value is stored verbatim and escaped only when
/// rendered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KvPair {
    /// Sanitized key, e.g. `fast_period`.
    pub key: String,
    /// Raw value text, e.g. `9` or `BTCUSDT`.
    pub value: String,
}

impl KvPair {
    /// Creates a pair, sanitizing the key and keeping the value as given.
    pub fn new(key: impl Into<String>, value: impl Into<String>) -> Self {
        Self {
            key: sanitize_key(&key.into()),
            value: value.into(),
        }
    }

    /// Renders this pair alone with the given options.
    pub fn render(&self, options: &FormatOptions) -> String {
        let escaped = escape_value(&self.value, options.quote_style);
        format!(
            "{key}{separator}{escaped}",
            key = self.key,
            separator = options.key_value_separator
        )
    }
}

/// An ordered collection of pairs with a duplicate-key policy.
///
/// Insertion order is the output order unless the render options request
/// sorting. With the default [`DuplicatePolicy::Replace`], re-pushing a
/// key updates its value without moving it, so a report's layout stays
/// stable while its numbers change.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct KvBuilder {
    /// The pairs collected so far, in insertion order.
    pub pairs: Vec<KvPair>,
    /// How repeated keys are handled by [`KvBuilder::push`].
    pub duplicate_policy: DuplicatePolicy,
}

impl KvBuilder {
    /// Creates an empty builder with the default duplicate policy.
    pub fn new() -> Self {
        Self::default()
    }

    /// Creates an empty builder with an explicit duplicate policy.
    pub fn with_policy(policy: DuplicatePolicy) -> Self {
        Self {
            pairs: Vec::new(),
            duplicate_policy: policy,
        }
    }

    /// Pushes a text pair. Returns `false` only when the policy is
    /// [`DuplicatePolicy::KeepFirst`] and the key already exists.
    pub fn push(&mut self, key: impl Into<String>, value: impl Into<String>) -> bool {
        self.push_pair(KvPair::new(key, value))
    }

    /// Pushes an already-built pair, applying the duplicate policy.
    pub fn push_pair(&mut self, pair: KvPair) -> bool {
        if self.duplicate_policy == DuplicatePolicy::KeepAll {
            self.pairs.push(pair);
            return true;
        }
        let found = self
            .pairs
            .iter_mut()
            .find(|existing| existing.key == pair.key);
        match found {
            Some(existing) => {
                if self.duplicate_policy == DuplicatePolicy::Replace {
                    existing.value = pair.value;
                    true
                } else {
                    false
                }
            }
            None => {
                self.pairs.push(pair);
                true
            }
        }
    }

    /// Pushes a signed integer value.
    pub fn push_int(&mut self, key: impl Into<String>, value: i64) -> bool {
        self.push(key, value.to_string())
    }

    /// Pushes an unsigned integer value.
    pub fn push_u64(&mut self, key: impl Into<String>, value: u64) -> bool {
        self.push(key, value.to_string())
    }

    /// Pushes a boolean value as `true` or `false`.
    pub fn push_bool(&mut self, key: impl Into<String>, value: bool) -> bool {
        self.push(key, format_bool(value))
    }

    /// Pushes a float value with a fixed number of decimal places
    /// (clamped to at most 12; see [`format_f64`]).
    pub fn push_f64(&mut self, key: impl Into<String>, value: f64, precision: usize) -> bool {
        self.push(key, format_f64(value, precision))
    }

    /// Pushes an optional text value, rendering `None` as `none`.
    pub fn push_optional(&mut self, key: impl Into<String>, value: Option<&str>) -> bool {
        self.push(key, format_opt_str(value))
    }

    /// Pushes a text value only when it is `Some`; returns whether a pair
    /// was pushed (or replaced) at all.
    pub fn push_if_some(&mut self, key: impl Into<String>, value: Option<&str>) -> bool {
        match value {
            Some(text) => self.push(key, text),
            None => false,
        }
    }

    /// Pushes a list of values joined with commas, e.g. `a,b,c`.
    pub fn push_list(&mut self, key: impl Into<String>, values: &[&str]) -> bool {
        self.push(key, join_values(values, ","))
    }

    /// Pushes every pair from another collection, applying the policy.
    pub fn extend(&mut self, pairs: impl IntoIterator<Item = KvPair>) {
        for pair in pairs {
            self.push_pair(pair);
        }
    }

    /// Looks up the first value stored for a key (the key is sanitized
    /// before lookup, matching how pairs are stored).
    pub fn get(&self, key: &str) -> Option<&str> {
        let wanted = sanitize_key(key);
        self.pairs
            .iter()
            .find(|pair| pair.key == wanted)
            .map(|pair| pair.value.as_str())
    }

    /// All keys in insertion order, including repeats under `KeepAll`.
    pub fn keys(&self) -> Vec<&str> {
        self.pairs.iter().map(|pair| pair.key.as_str()).collect()
    }

    /// Number of pairs currently stored.
    pub fn len(&self) -> usize {
        self.pairs.len()
    }

    /// Whether no pairs are stored.
    pub fn is_empty(&self) -> bool {
        self.pairs.is_empty()
    }

    /// Removes all pairs, keeping the duplicate policy.
    pub fn clear(&mut self) {
        self.pairs.clear();
    }

    /// Renders all pairs with the given options.
    pub fn render(&self, options: &FormatOptions) -> String {
        format_pairs(&self.pairs, options)
    }

    /// Renders all pairs with the default options (one pair per line).
    pub fn render_default(&self) -> String {
        self.render(&FormatOptions::default())
    }

    /// Consumes the builder and returns the stored pairs.
    pub fn into_pairs(self) -> Vec<KvPair> {
        self.pairs
    }
}

/// Sanitizes a raw key into a stable identifier: trimmed, lowercased,
/// with every character outside `a-z`, `0-9`, `_`, `.`, `-` replaced by
/// `_`, runs of `_` collapsed, and leading/trailing separators removed.
/// A leading digit gets a `_` prefix; an empty result becomes `"key"`.
pub fn sanitize_key(raw: &str) -> String {
    let mut cleaned = String::with_capacity(raw.len());
    for ch in raw.trim().chars() {
        let mapped = match ch {
            'A'..='Z' => ch.to_ascii_lowercase(),
            'a'..='z' | '0'..='9' | '.' | '-' => ch,
            _ => '_',
        };
        if mapped == '_' && cleaned.ends_with('_') {
            continue;
        }
        cleaned.push(mapped);
    }
    let trimmed = cleaned.trim_matches(['_', '.', '-']);
    if trimmed.is_empty() {
        return "key".to_string();
    }
    if trimmed.chars().next().is_some_and(|c| c.is_ascii_digit()) {
        format!("_{trimmed}")
    } else {
        trimmed.to_string()
    }
}

/// Whether a key is already in sanitized form: non-empty, starting with a
/// lowercase letter or `_`, followed by lowercase letters, digits, `_`,
/// `.`, or `-`.
pub fn is_valid_key(raw: &str) -> bool {
    let mut chars = raw.chars();
    match chars.next() {
        Some(first) if first.is_ascii_lowercase() || first == '_' => {}
        _ => return false,
    }
    chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '_' | '.' | '-'))
}

/// Whether a value must be quoted to stay unambiguous: empty values, and
/// values containing whitespace, `=`, quotes, backslashes, `#`, `;`, or
/// control characters.
pub fn needs_quoting(value: &str) -> bool {
    if value.is_empty() {
        return true;
    }
    for ch in value.chars() {
        if ch.is_whitespace()
            || ch.is_control()
            || matches!(ch, '=' | '"' | '\'' | '\\' | '#' | ';')
        {
            return true;
        }
    }
    false
}

/// Escapes a value according to the quote style. Quoted values escape
/// `\`, `"`, newline, carriage return, and tab as `\\`, `\"`, `\n`,
/// `\r`, `\t`; any other control character becomes `?`. With
/// [`QuoteStyle::Never`] the same control escaping happens but no quotes
/// are added.
pub fn escape_value(value: &str, style: QuoteStyle) -> String {
    let quote = match style {
        QuoteStyle::Auto => needs_quoting(value),
        QuoteStyle::Always => true,
        QuoteStyle::Never => false,
    };
    let mut out = String::with_capacity(value.len().saturating_add(2));
    if quote {
        out.push('"');
    }
    for ch in value.chars() {
        match ch {
            '\\' if quote => out.push_str("\\\\"),
            '"' if quote => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => out.push('?'),
            c => out.push(c),
        }
    }
    if quote {
        out.push('"');
    }
    out
}

/// Reverses [`escape_value`]: strips one pair of surrounding double
/// quotes when present and expands `\n`, `\r`, `\t`, `\\`, and `\"`.
/// Unknown escapes keep the escaped character; a trailing lone backslash
/// is kept. Malformed input never panics.
pub fn unescape_value(raw: &str) -> String {
    let trimmed = raw.trim();
    let inner = trimmed
        .strip_prefix('"')
        .and_then(|rest| rest.strip_suffix('"'))
        .unwrap_or(trimmed);
    let mut out = String::with_capacity(inner.len());
    let mut chars = inner.chars();
    while let Some(ch) = chars.next() {
        if ch != '\\' {
            out.push(ch);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('r') => out.push('\r'),
            Some('t') => out.push('\t'),
            Some(other) => out.push(other),
            None => out.push('\\'),
        }
    }
    out
}

/// Formats a float with a fixed number of decimal places (clamped to at
/// most 12). `NaN` renders as `nan`, infinities as `inf` / `-inf`, and
/// negative zero is normalized so it never renders with a minus sign.
pub fn format_f64(value: f64, precision: usize) -> String {
    if value.is_nan() {
        return "nan".to_string();
    }
    if value.is_infinite() {
        return if value.is_sign_positive() {
            "inf".to_string()
        } else {
            "-inf".to_string()
        };
    }
    let normalized = if value == 0.0 { 0.0 } else { value };
    let places = precision.min(12);
    format!("{normalized:.places$}")
}

/// Formats a boolean as `true` or `false`.
pub fn format_bool(value: bool) -> &'static str {
    if value {
        "true"
    } else {
        "false"
    }
}

/// Formats an optional text value, rendering `None` as `none`.
pub fn format_opt_str(value: Option<&str>) -> String {
    value.unwrap_or("none").to_string()
}

/// Joins values with a separator; an empty slice renders as empty text.
pub fn join_values(values: &[&str], separator: &str) -> String {
    values.join(separator)
}

/// Returns the pairs in the requested order. Sorting is stable: pairs
/// with equal keys keep their relative insertion order in both sorted
/// modes, which is what makes repeated reports byte-identical.
pub fn stable_sorted(pairs: &[KvPair], order: SortOrder) -> Vec<KvPair> {
    let mut sorted = pairs.to_vec();
    match order {
        SortOrder::Insertion => {}
        SortOrder::KeyAscending => sorted.sort_by(|a, b| a.key.cmp(&b.key)),
        SortOrder::KeyDescending => sorted.sort_by(|a, b| b.key.cmp(&a.key)),
    }
    sorted
}

/// Renders one pair with the default options, e.g. `symbol=BTCUSDT`.
pub fn format_pair(key: &str, value: &str) -> String {
    KvPair::new(key, value).render(&FormatOptions::default())
}

/// Renders pairs with the given options. An empty slice renders as empty
/// text (no trailing separator). With `align_keys`, keys are padded so
/// the separators form a column.
pub fn format_pairs(pairs: &[KvPair], options: &FormatOptions) -> String {
    let ordered = stable_sorted(pairs, options.sort_order);
    let width = if options.align_keys {
        ordered
            .iter()
            .map(|pair| pair.key.chars().count())
            .max()
            .unwrap_or(0)
    } else {
        0
    };
    let rendered: Vec<String> = ordered
        .iter()
        .map(|pair| {
            let escaped = escape_value(&pair.value, options.quote_style);
            if options.align_keys {
                format!(
                    "{key:<width$}{separator}{escaped}",
                    key = pair.key,
                    separator = options.key_value_separator
                )
            } else {
                pair.render(options)
            }
        })
        .collect();
    let mut out = rendered.join(&options.pair_separator);
    if options.trailing_separator && !out.is_empty() && !options.pair_separator.is_empty() {
        out.push_str(&options.pair_separator);
    }
    out
}

/// Renders a map's entries. A `BTreeMap` already iterates in key order,
/// so the output is deterministic regardless of insertion history; the
/// options' sort order is still honoured.
pub fn format_sorted_map(map: &BTreeMap<String, String>, options: &FormatOptions) -> String {
    let pairs: Vec<KvPair> = map
        .iter()
        .map(|(key, value)| KvPair::new(key.as_str(), value.as_str()))
        .collect();
    format_pairs(&pairs, options)
}

/// Renders a titled section: a `[title]` header line followed by the
/// pairs, one per line unless the options say otherwise. Brackets and
/// newlines in the title are replaced with `_`; an empty title becomes
/// `section`. With no pairs, only the header is returned.
pub fn format_section(title: &str, pairs: &[KvPair], options: &FormatOptions) -> String {
    let mut cleaned = String::with_capacity(title.len());
    for ch in title.trim().chars() {
        match ch {
            '[' | ']' | '\n' | '\r' => cleaned.push('_'),
            other => cleaned.push(other),
        }
    }
    let heading = if cleaned.is_empty() {
        "section".to_string()
    } else {
        cleaned
    };
    let body = format_pairs(pairs, options);
    if body.is_empty() {
        format!("[{heading}]")
    } else {
        format!("[{heading}]\n{body}")
    }
}

/// Parses `key=value` text back into pairs, accepting both one pair per
/// line and space-separated single-line output. Quoted values may contain
/// spaces and `=` signs; `#` at the start of a token begins a comment
/// that runs to the end of the line. Tokens without `=`, and pairs with
/// an empty key, are skipped. Keys are sanitized exactly as when pairs
/// are built, so formatted output round-trips.
pub fn parse_pairs(input: &str) -> Vec<KvPair> {
    let chars: Vec<char> = input.chars().collect();
    let mut pairs = Vec::new();
    let mut i = 0_usize;
    while i < chars.len() {
        while i < chars.len() && chars[i].is_whitespace() {
            i += 1;
        }
        if i >= chars.len() {
            break;
        }
        if chars[i] == '#' {
            while i < chars.len() && chars[i] != '\n' {
                i += 1;
            }
            continue;
        }
        let key_start = i;
        while i < chars.len() && chars[i] != '=' && !chars[i].is_whitespace() {
            i += 1;
        }
        if i >= chars.len() || chars[i] != '=' {
            continue;
        }
        let key: String = chars[key_start..i].iter().collect();
        i += 1;
        while i < chars.len() && (chars[i] == ' ' || chars[i] == '\t') {
            i += 1;
        }
        let value = if i < chars.len() && chars[i] == '"' {
            i += 1;
            let mut raw = String::new();
            while i < chars.len() {
                let ch = chars[i];
                if ch == '\\' && i + 1 < chars.len() {
                    raw.push(ch);
                    raw.push(chars[i + 1]);
                    i += 2;
                } else if ch == '"' {
                    i += 1;
                    break;
                } else {
                    raw.push(ch);
                    i += 1;
                }
            }
            unescape_value(&raw)
        } else {
            let value_start = i;
            while i < chars.len() && !chars[i].is_whitespace() {
                i += 1;
            }
            let raw: String = chars[value_start..i].iter().collect();
            unescape_value(&raw)
        };
        if !key.trim().is_empty() {
            pairs.push(KvPair::new(key, value));
        }
    }
    pairs
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn insertion_order_is_kept_and_replace_holds_position() {
        let mut builder = KvBuilder::new();
        assert!(builder.push("symbol", "BTCUSDT"));
        assert!(builder.push("timeframe", "15m"));
        assert!(builder.push_int("fast_period", 9));
        // Re-pushing updates the value without moving the pair.
        assert!(builder.push("timeframe", "1h"));
        assert_eq!(
            builder.render_default(),
            "symbol=BTCUSDT\ntimeframe=1h\nfast_period=9"
        );
        assert_eq!(builder.get("TIMEFRAME"), Some("1h"));
        assert_eq!(builder.keys(), vec!["symbol", "timeframe", "fast_period"]);
        assert_eq!(builder.len(), 3);
        assert!(!builder.is_empty());
    }

    #[test]
    fn duplicate_policies_keep_first_and_keep_all() {
        let mut first = KvBuilder::with_policy(DuplicatePolicy::KeepFirst);
        assert!(first.push("mode", "paper"));
        assert!(!first.push("mode", "other"));
        assert_eq!(first.render_default(), "mode=paper");

        let mut all = KvBuilder::with_policy(DuplicatePolicy::KeepAll);
        assert!(all.push("tag", "a"));
        assert!(all.push("tag", "b"));
        assert_eq!(all.render_default(), "tag=a\ntag=b");
        all.clear();
        assert!(all.is_empty());
        assert_eq!(all.render_default(), "");
    }

    #[test]
    fn sorted_output_is_stable_for_equal_keys() {
        let pairs = vec![
            KvPair::new("tag", "first"),
            KvPair::new("alpha", "1"),
            KvPair::new("tag", "second"),
            KvPair::new("beta", "2"),
        ];
        let ascending = FormatOptions::new().with_sort_order(SortOrder::KeyAscending);
        assert_eq!(
            format_pairs(&pairs, &ascending),
            "alpha=1\nbeta=2\ntag=first\ntag=second"
        );
        let descending = FormatOptions::new().with_sort_order(SortOrder::KeyDescending);
        assert_eq!(
            format_pairs(&pairs, &descending),
            "tag=first\ntag=second\nbeta=2\nalpha=1"
        );
    }

    #[test]
    fn quoting_round_trips_through_parse() {
        let mut builder = KvBuilder::new();
        builder.push("symbol", "BTCUSDT");
        builder.push("note", "fast crosses slow");
        builder.push("formula", "a=b");
        builder.push("empty", "");
        builder.push("multiline", "one\ntwo");
        let rendered = builder.render_default();
        assert!(rendered.contains("note=\"fast crosses slow\""));
        assert!(rendered.contains("empty=\"\""));
        assert!(rendered.contains("multiline=\"one\\ntwo\""));
        let parsed = parse_pairs(&rendered);
        assert_eq!(parsed, builder.into_pairs());
    }

    #[test]
    fn quote_styles_behave_as_documented() {
        assert_eq!(escape_value("plain", QuoteStyle::Auto), "plain");
        assert_eq!(escape_value("plain", QuoteStyle::Always), "\"plain\"");
        assert_eq!(escape_value("two words", QuoteStyle::Never), "two words");
        assert_eq!(escape_value("a\nb", QuoteStyle::Never), "a\\nb");
        assert!(needs_quoting(""));
        assert!(needs_quoting("a b"));
        assert!(!needs_quoting("15m"));
        assert_eq!(unescape_value("\"a\\nb\""), "a\nb");
        assert_eq!(unescape_value("trailing\\"), "trailing\\");
    }

    #[test]
    fn keys_are_sanitized_and_validated() {
        assert_eq!(sanitize_key(" Fast Period! "), "fast_period");
        assert_eq!(sanitize_key("9lives"), "_9lives");
        assert_eq!(sanitize_key(""), "key");
        assert_eq!(sanitize_key("---"), "key");
        assert_eq!(sanitize_key("a__b"), "a_b");
        assert!(is_valid_key("fast_period"));
        assert!(is_valid_key("_private"));
        assert!(!is_valid_key("Fast"));
        assert!(!is_valid_key("9lives"));
        assert!(!is_valid_key(""));
        assert_eq!(format_pair("Symbol", "BTCUSDT"), "symbol=BTCUSDT");
    }

    #[test]
    fn scalar_formatting_is_deterministic() {
        assert_eq!(format_f64(1.5, 2), "1.50");
        assert_eq!(format_f64(-0.0, 3), "0.000");
        assert_eq!(format_f64(f64::NAN, 2), "nan");
        assert_eq!(format_f64(f64::INFINITY, 2), "inf");
        assert_eq!(format_f64(f64::NEG_INFINITY, 2), "-inf");
        assert_eq!(format_f64(2.25, 99).len(), 14);
        assert_eq!(format_bool(true), "true");
        assert_eq!(format_bool(false), "false");
        assert_eq!(format_opt_str(None), "none");
        assert_eq!(format_opt_str(Some("x")), "x");
        assert_eq!(join_values(&["a", "b"], ","), "a,b");
        assert_eq!(join_values(&[], ","), "");
    }

    #[test]
    fn typed_pushes_and_options_compose() {
        let mut builder = KvBuilder::new();
        builder.push_bool("testnet_only", true);
        builder.push_u64("candles", 500);
        builder.push_f64("last_close", 97412.5, 2);
        builder.push_optional("signal", None);
        assert!(!builder.push_if_some("missing", None));
        assert!(builder.push_if_some("present", Some("yes")));
        builder.push_list("periods", &["9", "21"]);
        let options = FormatOptions::single_line().with_trailing_separator(true);
        assert_eq!(
            builder.render(&options),
            "testnet_only=true candles=500 last_close=97412.50 signal=none \
             present=yes periods=9,21 "
        );
    }

    #[test]
    fn aligned_keys_pad_to_a_column() {
        let pairs = vec![KvPair::new("a", "1"), KvPair::new("longer", "2")];
        let options = FormatOptions::new()
            .with_align_keys(true)
            .with_trailing_separator(true);
        assert_eq!(format_pairs(&pairs, &options), "a     =1\nlonger=2\n");
        assert_eq!(format_pairs(&[], &options), "");
    }

    #[test]
    fn parse_handles_comments_and_malformed_tokens() {
        let input = "# header comment\nsymbol=BTCUSDT stray\n=orphan\n\
                     note=\"two words\" empty=\n";
        let parsed = parse_pairs(input);
        assert_eq!(
            parsed,
            vec![
                KvPair::new("symbol", "BTCUSDT"),
                KvPair::new("note", "two words"),
                KvPair::new("empty", ""),
            ]
        );
        assert!(parse_pairs("").is_empty());
        assert!(parse_pairs("no pairs here").is_empty());
        assert_eq!(parse_pairs("key=\"unterminated").len(), 1);
    }

    #[test]
    fn sections_and_sorted_maps_render_stably() {
        let pairs = vec![KvPair::new("fast", "9"), KvPair::new("slow", "21")];
        assert_eq!(
            format_section("strategy", &pairs, &FormatOptions::default()),
            "[strategy]\nfast=9\nslow=21"
        );
        assert_eq!(
            format_section("  ", &[], &FormatOptions::default()),
            "[section]"
        );
        assert_eq!(
            format_section("a[b]\nc", &[], &FormatOptions::default()),
            "[a_b__c]"
        );

        let mut map = BTreeMap::new();
        map.insert("timeframe".to_string(), "15m".to_string());
        map.insert("symbol".to_string(), "BTCUSDT".to_string());
        assert_eq!(
            format_sorted_map(&map, &FormatOptions::default()),
            "symbol=BTCUSDT\ntimeframe=15m"
        );
    }

    #[test]
    fn extend_and_into_pairs_preserve_order() {
        let mut builder = KvBuilder::new();
        builder.extend([KvPair::new("b", "2"), KvPair::new("a", "1")]);
        builder.extend([KvPair::new("b", "3")]);
        assert_eq!(
            builder.into_pairs(),
            vec![KvPair::new("b", "3"), KvPair::new("a", "1")]
        );
    }
}
