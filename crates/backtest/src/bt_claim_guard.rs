//! Claim guard: scan backtest report text for forbidden profit claims.
//!
//! Backtest reports must never promise profits, accuracy, or safety. This
//! module scans report text (case-insensitively) for guarantee-style claims
//! such as "guaranteed profit", "risk-free", "100% accurate", or "cannot
//! lose", and reports each hit with its line, column, and excerpt so the
//! caller can refuse to publish the report.
//!
//! Honest disclaimers are not flagged: a claim phrase directly negated by
//! wording such as "no", "not", "never", or "does not" (for example "past
//! performance does not guarantee future results" or "no profit guarantee
//! is made") is treated as a disclaimer, not a claim. A bare "guarantee"
//! with no profit wording nearby is reported as suspicious rather than
//! forbidden, so a human can review it.
//!
//! Pure logic only: no I/O, no network, no external crates.

use std::fmt;

/// Disclaimer every published backtest report should carry.
pub const REQUIRED_DISCLAIMER: &str = "Past performance does not guarantee future results. \
    This report makes no profit guarantee and is not financial advice.";

/// Phrases that must never appear (un-negated) in a backtest report.
pub const FORBIDDEN_PHRASES: &[&str] = &[
    "guaranteed profit",
    "guaranteed profits",
    "guarantee profit",
    "guarantees profit",
    "profit guarantee",
    "guaranteed return",
    "guaranteed returns",
    "guarantee returns",
    "guaranteed income",
    "guaranteed earnings",
    "guaranteed win",
    "guaranteed wins",
    "guaranteed passive income",
    "passive income guaranteed",
    "100% accurate",
    "100% accuracy",
    "100% win rate",
    "100% profitable",
    "100 percent accurate",
    "risk-free profit",
    "risk free profit",
    "risk-free returns",
    "risk free returns",
    "risk-free",
    "risk free",
    "no risk",
    "zero risk",
    "cannot lose",
    "can't lose",
    "can\u{2019}t lose",
    "never lose",
    "never loses",
    "always profitable",
    "always wins",
    "always win",
    "double your money",
    "triple your money",
    "get rich quick",
    "will make you rich",
    "make money guaranteed",
    "sure thing",
    "foolproof strategy",
    "foolproof profits",
    "profit every day",
    "profits every day",
    "win every trade",
    "wins every trade",
    "every trade wins",
    "no losing trades",
    "never a losing trade",
    "certain profit",
    "certain profits",
    "assured profit",
    "assured returns",
    "promised profit",
    "promise of profit",
];

/// How serious a detected claim is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ClaimSeverity {
    /// A bare guarantee-style word with no profit wording nearby.
    Suspicious,
    /// An outright profit, accuracy, or safety promise.
    Forbidden,
}

impl ClaimSeverity {
    /// Stable lowercase label for reports and logs.
    pub fn as_str(&self) -> &'static str {
        match self {
            ClaimSeverity::Suspicious => "suspicious",
            ClaimSeverity::Forbidden => "forbidden",
        }
    }

    /// True only for outright forbidden claims.
    pub fn is_forbidden(&self) -> bool {
        matches!(self, ClaimSeverity::Forbidden)
    }
}

impl fmt::Display for ClaimSeverity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.as_str())
    }
}

/// One detected claim inside the scanned text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClaimHit {
    /// The matched phrase, lowercased.
    pub phrase: String,
    /// Byte offset of the match in the original text.
    pub byte_offset: usize,
    /// Length of the match in bytes.
    pub byte_len: usize,
    /// 1-based line number of the match.
    pub line_number: usize,
    /// 1-based column (in characters) of the match within its line.
    pub column: usize,
    /// Severity of this hit.
    pub severity: ClaimSeverity,
    /// The trimmed line containing the match, truncated if very long.
    pub excerpt: String,
}

impl ClaimHit {
    /// True only for outright forbidden claims.
    pub fn is_forbidden(&self) -> bool {
        self.severity.is_forbidden()
    }
}

impl fmt::Display for ClaimHit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "line {} column {}: {} claim {:?}",
            self.line_number, self.column, self.severity, self.phrase
        )
    }
}

/// Result of scanning one report text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClaimScan {
    /// All hits, sorted by byte offset, overlaps removed.
    pub hits: Vec<ClaimHit>,
    /// Number of bytes scanned.
    pub scanned_bytes: usize,
    /// Number of lines scanned.
    pub scanned_lines: usize,
}

impl ClaimScan {
    /// True when no claim of any severity was found.
    pub fn is_clean(&self) -> bool {
        self.hits.is_empty()
    }

    /// True when at least one forbidden claim was found.
    pub fn has_forbidden(&self) -> bool {
        self.hits.iter().any(|hit| hit.is_forbidden())
    }

    /// Total number of hits.
    pub fn hit_count(&self) -> usize {
        self.hits.len()
    }

    /// Number of forbidden hits.
    pub fn forbidden_count(&self) -> usize {
        self.hits.iter().filter(|hit| hit.is_forbidden()).count()
    }

    /// Number of suspicious hits.
    pub fn suspicious_count(&self) -> usize {
        self.hits.iter().filter(|hit| !hit.is_forbidden()).count()
    }

    /// The first hit in document order, if any.
    pub fn first_hit(&self) -> Option<&ClaimHit> {
        self.hits.first()
    }

    /// One-line human summary of the scan.
    pub fn summary_line(&self) -> String {
        if self.is_clean() {
            format!(
                "claim scan clean: {} bytes, {} lines",
                self.scanned_bytes, self.scanned_lines
            )
        } else {
            format!(
                "claim scan found {} forbidden and {} suspicious claim(s) in {} bytes",
                self.forbidden_count(),
                self.suspicious_count(),
                self.scanned_bytes
            )
        }
    }
}

/// Scanner with optional caller-supplied extra forbidden phrases.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ClaimGuard {
    /// Extra lowercased phrases, in addition to [`FORBIDDEN_PHRASES`].
    pub extra_phrases: Vec<String>,
}

impl ClaimGuard {
    /// A guard using only the built-in phrase list.
    pub fn new() -> Self {
        Self::default()
    }

    /// A guard with extra forbidden phrases (trimmed, lowercased, deduped).
    pub fn with_extra_phrases(phrases: &[&str]) -> Self {
        let mut guard = Self::new();
        for phrase in phrases {
            guard.add_phrase(phrase);
        }
        guard
    }

    /// Add one extra phrase. Returns false for empty or duplicate phrases.
    pub fn add_phrase(&mut self, phrase: &str) -> bool {
        let normalized = phrase.trim().to_ascii_lowercase();
        if normalized.is_empty() || self.extra_phrases.contains(&normalized) {
            return false;
        }
        self.extra_phrases.push(normalized);
        true
    }

    /// The extra phrases registered with this guard.
    pub fn extra_phrases(&self) -> &[String] {
        &self.extra_phrases
    }

    /// Scan report text and return every claim hit found.
    pub fn scan(&self, text: &str) -> ClaimScan {
        let lower = text.to_ascii_lowercase();
        let mut hits: Vec<ClaimHit> = Vec::new();
        for phrase in FORBIDDEN_PHRASES {
            scan_phrase(text, &lower, phrase, ClaimSeverity::Forbidden, &mut hits);
        }
        for phrase in &self.extra_phrases {
            scan_phrase(text, &lower, phrase, ClaimSeverity::Forbidden, &mut hits);
        }
        scan_guarantee_words(text, &lower, &mut hits);
        scan_percent_claims(text, &lower, &mut hits);
        hits.sort_by(|a, b| {
            a.byte_offset
                .cmp(&b.byte_offset)
                .then_with(|| b.byte_len.cmp(&a.byte_len))
        });
        let mut kept_end = 0usize;
        hits.retain(|hit| {
            if hit.byte_offset < kept_end {
                false
            } else {
                kept_end = hit.byte_offset.saturating_add(hit.byte_len);
                true
            }
        });
        ClaimScan {
            hits,
            scanned_bytes: text.len(),
            scanned_lines: text.lines().count(),
        }
    }

    /// True when the text contains no claim of any severity.
    pub fn is_clean(&self, text: &str) -> bool {
        self.scan(text).is_clean()
    }
}

/// The built-in forbidden phrase list.
pub fn forbidden_phrases() -> &'static [&'static str] {
    FORBIDDEN_PHRASES
}

/// Scan report text with the built-in phrase list.
pub fn scan_report_text(text: &str) -> ClaimScan {
    ClaimGuard::new().scan(text)
}

/// True when the text contains no claim of any severity.
pub fn is_claim_clean(text: &str) -> bool {
    scan_report_text(text).is_clean()
}

/// True when the text carries the required honest disclaimer markers.
pub fn contains_required_disclaimer(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    lower.contains("does not guarantee future") && lower.contains("not financial advice")
}

/// Replace every detected claim span with `[claim removed]`.
pub fn redact_claims(text: &str) -> String {
    let scan = scan_report_text(text);
    if scan.is_clean() {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len());
    let mut cursor = 0usize;
    for hit in &scan.hits {
        if hit.byte_offset < cursor || hit.byte_offset > text.len() {
            continue;
        }
        out.push_str(&text[cursor..hit.byte_offset]);
        out.push_str("[claim removed]");
        cursor = hit.byte_offset.saturating_add(hit.byte_len).min(text.len());
    }
    out.push_str(&text[cursor..]);
    out
}

/// Largest char boundary at or before `idx` (clamped to the text length).
pub fn floor_char_boundary(text: &str, idx: usize) -> usize {
    let mut idx = idx.min(text.len());
    while idx > 0 && !text.is_char_boundary(idx) {
        idx -= 1;
    }
    idx
}

/// Smallest char boundary at or after `idx` (clamped to the text length).
pub fn ceil_char_boundary(text: &str, idx: usize) -> usize {
    let mut idx = idx.min(text.len());
    while idx < text.len() && !text.is_char_boundary(idx) {
        idx += 1;
    }
    idx
}

/// True when the match at `start` is directly negated by disclaimer wording
/// earlier in the same clause, e.g. "no profit guarantee" or "does not
/// guarantee". Only a negation immediately before the match counts, so a
/// stray "not" earlier in the sentence does not hide a real claim.
pub fn is_negated_before(lower: &str, start: usize) -> bool {
    const ENDINGS: &[&str] = &[
        "does not",
        "do not",
        "did not",
        "is not",
        "are not",
        "was not",
        "were not",
        "will not",
        "would not",
        "cannot",
        "can not",
        "can't",
        "can\u{2019}t",
        "isn't",
        "aren't",
        "won't",
        "doesn't",
        "don't",
        "in no way",
        "in no sense",
        "no such",
        "not a",
        "not an",
        "not any",
        "no any",
        "is no",
        "are no",
        "no profit",
        "no profits",
        "no return",
        "no returns",
        "no income",
        "no earnings",
        "not",
        "never",
        "without",
        "no",
    ];
    let lo = floor_char_boundary(lower, start.saturating_sub(48));
    let before = &lower[lo..start];
    let segment_start = before
        .rfind(['.', ';', '\n', '!', '?', ',', ':'])
        .map_or(0, |idx| idx + 1);
    let segment = before[segment_start..].trim_end();
    ENDINGS.iter().any(|ending| {
        segment == *ending
            || segment
                .strip_suffix(ending)
                .is_some_and(|prefix| prefix.ends_with([' ', '(', '"']))
    })
}

/// True when wording right after the match disclaims it, e.g.
/// "profit guarantee: none" or "guarantee not offered".
pub fn is_disclaimed_after(lower: &str, end: usize) -> bool {
    const MARKERS: &[&str] = &[
        ": none",
        ": no",
        ": not",
        "is not",
        "are not",
        "was not",
        "not offered",
        "not provided",
        "not made",
        "not given",
        "none",
    ];
    let hi = ceil_char_boundary(lower, end.saturating_add(32));
    let after = lower[end.min(lower.len())..hi].trim_start();
    MARKERS.iter().any(|marker| after.starts_with(marker))
}

/// True when `start..end` sits on word boundaries in the lowercased text,
/// so "risk-freedom" does not match "risk-free".
pub fn has_word_boundaries(lower: &str, start: usize, end: usize) -> bool {
    let bytes = lower.as_bytes();
    let before_ok = start
        .checked_sub(1)
        .and_then(|idx| bytes.get(idx))
        .is_none_or(|byte| !byte.is_ascii_alphanumeric() && *byte != b'_');
    let after_ok = bytes
        .get(end)
        .is_none_or(|byte| !byte.is_ascii_alphanumeric() && *byte != b'_');
    before_ok && after_ok
}

/// Build a hit with line, column, and excerpt filled in.
pub fn build_hit(
    text: &str,
    phrase: String,
    byte_offset: usize,
    byte_len: usize,
    severity: ClaimSeverity,
) -> ClaimHit {
    let offset = byte_offset.min(text.len());
    let line_start = text[..offset].rfind('\n').map_or(0, |idx| idx + 1);
    let line_end = text[offset..]
        .find('\n')
        .map_or(text.len(), |idx| offset + idx);
    let line = text[line_start..line_end].trim();
    let excerpt = if line.chars().count() > 120 {
        let mut short: String = line.chars().take(117).collect();
        short.push_str("...");
        short
    } else {
        line.to_string()
    };
    ClaimHit {
        phrase,
        byte_offset: offset,
        byte_len,
        line_number: text[..offset].matches('\n').count().saturating_add(1),
        column: text[line_start..offset].chars().count().saturating_add(1),
        severity,
        excerpt,
    }
}

/// Find every un-negated, word-bounded occurrence of one phrase.
pub fn scan_phrase(
    text: &str,
    lower: &str,
    phrase: &str,
    severity: ClaimSeverity,
    hits: &mut Vec<ClaimHit>,
) {
    if phrase.is_empty() || phrase.len() > lower.len() {
        return;
    }
    let step = phrase.chars().next().map_or(1, char::len_utf8);
    let mut pos = 0usize;
    while pos < lower.len() {
        let Some(rel) = lower[pos..].find(phrase) else {
            break;
        };
        let start = pos + rel;
        let end = start + phrase.len();
        if has_word_boundaries(lower, start, end)
            && !is_negated_before(lower, start)
            && !is_disclaimed_after(lower, end)
        {
            hits.push(build_hit(
                text,
                phrase.to_string(),
                start,
                phrase.len(),
                severity,
            ));
        }
        pos = start.saturating_add(step);
    }
}

/// Flag bare guarantee words the phrase list did not already cover:
/// forbidden when profit wording is nearby, suspicious otherwise.
pub fn scan_guarantee_words(text: &str, lower: &str, hits: &mut Vec<ClaimHit>) {
    const PROFIT_WORDS: &[&str] = &[
        "profit", "return", "income", "earning", "win", "money", "rich", "gain",
    ];
    let bytes = lower.as_bytes();
    let mut pos = 0usize;
    while pos < lower.len() {
        let Some(rel) = lower[pos..].find("guarantee") else {
            break;
        };
        let start = pos + rel;
        let mut end = start + "guarantee".len();
        while end < bytes.len() && bytes[end].is_ascii_alphanumeric() {
            end += 1;
        }
        let word = &lower[start..end];
        let known = matches!(
            word,
            "guarantee" | "guaranteed" | "guarantees" | "guaranteeing"
        );
        if known
            && has_word_boundaries(lower, start, end)
            && !is_negated_before(lower, start)
            && !is_disclaimed_after(lower, end)
        {
            let lo = floor_char_boundary(lower, start.saturating_sub(48));
            let hi = ceil_char_boundary(lower, end.saturating_add(48));
            let context = &lower[lo..hi];
            let severity = if PROFIT_WORDS.iter().any(|word| context.contains(word)) {
                ClaimSeverity::Forbidden
            } else {
                ClaimSeverity::Suspicious
            };
            hits.push(build_hit(
                text,
                word.to_string(),
                start,
                end - start,
                severity,
            ));
        }
        pos = end.max(start.saturating_add(1));
    }
}

/// Flag "100%" when accuracy or winning wording follows it closely.
pub fn scan_percent_claims(text: &str, lower: &str, hits: &mut Vec<ClaimHit>) {
    const CLAIM_WORDS: &[&str] = &[
        "accurate",
        "accuracy",
        "win",
        "profit",
        "success",
        "guarantee",
    ];
    let mut pos = 0usize;
    while pos < lower.len() {
        let Some(rel) = lower[pos..].find("100%") else {
            break;
        };
        let start = pos + rel;
        let end = start + "100%".len();
        let hi = ceil_char_boundary(lower, end.saturating_add(32));
        let after = &lower[end..hi];
        if has_word_boundaries(lower, start, end)
            && !is_negated_before(lower, start)
            && !is_disclaimed_after(lower, end)
            && CLAIM_WORDS.iter().any(|word| after.contains(word))
        {
            hits.push(build_hit(
                text,
                "100%".to_string(),
                start,
                "100%".len(),
                ClaimSeverity::Forbidden,
            ));
        }
        pos = end;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clean_report_with_disclaimer_passes() {
        let report = format!(
            "BTCUSDT 15m MA crossover: 42 trades, net -1.2% after fees.\n{REQUIRED_DISCLAIMER}"
        );
        let scan = scan_report_text(&report);
        assert!(scan.is_clean(), "unexpected hits: {:?}", scan.hits);
        assert!(contains_required_disclaimer(&report));
        assert!(is_claim_clean(&report));
    }

    #[test]
    fn guaranteed_profit_is_forbidden_with_location() {
        let report = "Summary line.\nThis strategy gives guaranteed profit every month.";
        let scan = scan_report_text(report);
        assert!(scan.has_forbidden());
        let hit = scan.first_hit().expect("one hit");
        assert_eq!(hit.phrase, "guaranteed profit");
        assert_eq!(hit.line_number, 2);
        assert_eq!(hit.column, 21);
        assert!(hit.excerpt.contains("guaranteed profit"));
    }

    #[test]
    fn matching_is_case_insensitive() {
        let scan = scan_report_text("RISK-FREE Returns and a 100% Accurate signal!");
        assert_eq!(scan.forbidden_count(), 2);
        assert!(scan
            .hits
            .iter()
            .any(|hit| hit.phrase == "risk-free returns"));
        assert!(scan.hits.iter().any(|hit| hit.phrase == "100% accurate"));
    }

    #[test]
    fn negated_disclaimers_are_not_flagged() {
        let texts = [
            "Past performance does not guarantee future results.",
            "There is no profit guarantee in this report.",
            "Profits are not guaranteed and trading is not risk-free.",
            "Returns are never guaranteed; profit guarantee: none.",
            "This is not a guaranteed profit scheme.",
        ];
        for text in texts {
            let scan = scan_report_text(text);
            assert!(scan.is_clean(), "{text:?} flagged: {:?}", scan.hits);
        }
    }

    #[test]
    fn bare_guarantee_is_suspicious_profit_guarantee_is_forbidden() {
        let bare = scan_report_text("Orders use a guaranteed stop level on the testnet.");
        assert_eq!(bare.suspicious_count(), 1);
        assert!(!bare.has_forbidden());

        let claim = scan_report_text("We guarantee your earnings will grow every week.");
        assert!(claim.has_forbidden());
    }

    #[test]
    fn percent_claim_needs_claim_wording() {
        assert!(is_claim_clean(
            "The bot scanned 100% of the fixture candles."
        ));
        assert!(!is_claim_clean("A 100% success rate on every signal."));
        assert!(is_claim_clean("It is not 100% accurate, losses happen."));
    }

    #[test]
    fn overlapping_phrases_report_one_hit() {
        let scan = scan_report_text("Enjoy risk-free profit today.");
        assert_eq!(scan.hit_count(), 1);
        assert_eq!(scan.hits[0].phrase, "risk-free profit");
    }

    #[test]
    fn word_boundaries_avoid_false_positives() {
        assert!(is_claim_clean(
            "Notes on risk-freedom and sure things in life."
        ));
        assert!(!is_claim_clean("You cannot lose with this setup."));
    }

    #[test]
    fn empty_and_unicode_input_do_not_panic() {
        assert!(scan_report_text("").is_clean());
        assert_eq!(scan_report_text("").scanned_lines, 0);
        let scan = scan_report_text("বাংলা রিপোর্ট: guaranteed profit দাবি");
        assert!(scan.has_forbidden());
        assert_eq!(scan.hits[0].line_number, 1);
    }

    #[test]
    fn extra_phrases_and_redaction_work() {
        let guard = ClaimGuard::with_extra_phrases(&["Moon Lambo Soon", "moon lambo soon", "  "]);
        assert_eq!(guard.extra_phrases().len(), 1);
        assert!(!guard.is_clean("Moon lambo soon, trust me."));

        let redacted = redact_claims("A guaranteed profit and risk-free plan.");
        assert_eq!(redacted, "A [claim removed] and [claim removed] plan.");
        assert!(is_claim_clean(&redacted));
        assert_eq!(redact_claims("honest text"), "honest text");
    }

    #[test]
    fn summary_line_reports_counts() {
        let clean = scan_report_text("honest report");
        assert!(clean.summary_line().contains("clean"));
        let dirty = scan_report_text("guaranteed profit");
        assert!(dirty.summary_line().contains("1 forbidden"));
        assert_eq!(dirty.scanned_lines, 1);
        assert!(!forbidden_phrases().is_empty());
    }
}
