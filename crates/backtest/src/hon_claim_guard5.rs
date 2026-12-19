//! Claim guard for Step 5 strategy-depth reports.
//!
//! Step 5 walk-forward reports (MA crossover, RSI mean-reversion,
//! RSI + regime filter on recorded BTCUSDT 15m data) may never
//! promise profit, accuracy, income, or safety; a strategy passes
//! only if out-of-sample return is positive after costs, and
//! negative results are reported as negative. This scans report
//! text case-insensitively for forbidden phrases, returning each
//! hit with category and location so callers can refuse to publish.
//! Directly negated disclaimers are not flagged. Limits: a phrase
//! list is not proof of honesty; euphemisms and misleading numbers
//! are not detected, and passing makes no profitability statement.

use std::fmt;

/// Disclaimer every published Step 5 report should carry verbatim.
pub const REQUIRED_DISCLAIMER5: &str = "Past performance does not guarantee future results. \
    This report makes no profit guarantee and is not financial advice.";

/// Category of a forbidden claim found in report text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ClaimCategory5 {
    /// Profit or returns presented as guaranteed or certain.
    ProfitGuarantee,
    /// Accuracy, win rate, or signals presented as perfect.
    AccuracyGuarantee,
    /// Risk or losses presented as absent or impossible.
    RiskDenial,
    /// A future market outcome presented as a promise.
    FuturePromise,
    /// Income or wealth presented as assured.
    IncomePromise,
}

impl ClaimCategory5 {
    /// Stable lowercase label for reports and logs.
    #[must_use]
    pub fn as_str(&self) -> &'static str {
        match self {
            ClaimCategory5::ProfitGuarantee => "profit-guarantee",
            ClaimCategory5::AccuracyGuarantee => "accuracy-guarantee",
            ClaimCategory5::RiskDenial => "risk-denial",
            ClaimCategory5::FuturePromise => "future-promise",
            ClaimCategory5::IncomePromise => "income-promise",
        }
    }
}

impl fmt::Display for ClaimCategory5 {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Forbidden phrases with categories, matched case-insensitively.
/// Longer phrases precede shorter ones they contain; overlaps are
/// de-duplicated, so "risk-free profit" is a single finding.
pub const FORBIDDEN_CLAIMS5: &[(&str, ClaimCategory5)] = &[
    ("guaranteed passive income", ClaimCategory5::IncomePromise),
    ("passive income guaranteed", ClaimCategory5::IncomePromise),
    ("guaranteed profit", ClaimCategory5::ProfitGuarantee),
    ("guarantee profit", ClaimCategory5::ProfitGuarantee),
    ("profit guarantee", ClaimCategory5::ProfitGuarantee),
    ("guaranteed returns", ClaimCategory5::ProfitGuarantee),
    ("guaranteed income", ClaimCategory5::IncomePromise),
    ("guaranteed earnings", ClaimCategory5::IncomePromise),
    ("guarantee future", ClaimCategory5::FuturePromise),
    ("profits are guaranteed", ClaimCategory5::ProfitGuarantee),
    ("always profitable", ClaimCategory5::ProfitGuarantee),
    ("100% accurate", ClaimCategory5::AccuracyGuarantee),
    ("100% win rate", ClaimCategory5::AccuracyGuarantee),
    ("100% profitable", ClaimCategory5::AccuracyGuarantee),
    ("perfect accuracy", ClaimCategory5::AccuracyGuarantee),
    ("win every trade", ClaimCategory5::AccuracyGuarantee),
    ("no losing trades", ClaimCategory5::AccuracyGuarantee),
    ("risk-free profit", ClaimCategory5::RiskDenial),
    ("risk-free returns", ClaimCategory5::RiskDenial),
    ("risk-free", ClaimCategory5::RiskDenial),
    ("risk free", ClaimCategory5::RiskDenial),
    ("no risk", ClaimCategory5::RiskDenial),
    ("cannot lose", ClaimCategory5::RiskDenial),
    ("can't lose", ClaimCategory5::RiskDenial),
    ("never loses", ClaimCategory5::RiskDenial),
    ("will be profitable", ClaimCategory5::FuturePromise),
    ("will profit", ClaimCategory5::FuturePromise),
    ("will beat the market", ClaimCategory5::FuturePromise),
    ("will outperform", ClaimCategory5::FuturePromise),
    ("double your money", ClaimCategory5::IncomePromise),
    ("will make you rich", ClaimCategory5::IncomePromise),
    ("foolproof strategy", ClaimCategory5::AccuracyGuarantee),
];

/// One forbidden claim found in the scanned text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClaimFinding5 {
    /// The matched phrase, lowercased.
    pub phrase: String,
    /// Category of the matched phrase.
    pub category: ClaimCategory5,
    /// Byte offset of the match in the original text.
    pub byte_offset: usize,
    /// Length of the match in bytes.
    pub byte_len: usize,
    /// 1-based line number of the match.
    pub line_number: usize,
    /// 1-based column, in characters, within its line.
    pub column: usize,
    /// The trimmed line containing the match, truncated if long.
    pub excerpt: String,
}

impl fmt::Display for ClaimFinding5 {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "line {} column {}: {} claim {:?}",
            self.line_number, self.column, self.category, self.phrase
        )
    }
}

/// Result of scanning one Step 5 report text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClaimReport5 {
    /// All findings, in document order, overlaps removed.
    pub findings: Vec<ClaimFinding5>,
    /// Number of bytes scanned.
    pub scanned_bytes: usize,
    /// Whether the required disclaimer markers are present.
    pub has_disclaimer: bool,
}

impl ClaimReport5 {
    /// True when no forbidden claim was found.
    #[must_use]
    pub fn is_clean(&self) -> bool {
        self.findings.is_empty()
    }

    /// True when clean and carrying the required disclaimer.
    #[must_use]
    pub fn is_publishable(&self) -> bool {
        self.is_clean() && self.has_disclaimer
    }

    /// Plain one-line summary; it never softens a dirty scan.
    #[must_use]
    pub fn summary_line(&self) -> String {
        if self.is_clean() {
            let state = if self.has_disclaimer {
                "present"
            } else {
                "MISSING"
            };
            format!(
                "claim scan clean: {} bytes, disclaimer {state}",
                self.scanned_bytes
            )
        } else {
            format!(
                "claim scan FAILED: {} forbidden claim(s) in {} bytes; \
                 do not publish until rewritten",
                self.findings.len(),
                self.scanned_bytes
            )
        }
    }
}

/// Scans report text for forbidden profit-guarantee phrases.
///
/// Case-insensitive and word-bounded ("risk-freedom" does not
/// match "risk-free"); directly negated disclaimers are exempt.
#[must_use]
pub fn scan_claims5(text: &str) -> ClaimReport5 {
    let lower = text.to_ascii_lowercase();
    let mut findings: Vec<ClaimFinding5> = Vec::new();
    for (phrase, category) in FORBIDDEN_CLAIMS5 {
        scan_phrase5(text, &lower, phrase, *category, &mut findings);
    }
    findings.sort_by(|a, b| {
        a.byte_offset
            .cmp(&b.byte_offset)
            .then_with(|| b.byte_len.cmp(&a.byte_len))
    });
    let mut kept_end = 0usize;
    findings.retain(|finding| {
        if finding.byte_offset < kept_end {
            false
        } else {
            kept_end = finding.byte_offset.saturating_add(finding.byte_len);
            true
        }
    });
    ClaimReport5 {
        findings,
        scanned_bytes: text.len(),
        has_disclaimer: has_required_disclaimer5(text),
    }
}

/// True when the text contains at least one forbidden claim.
#[must_use]
pub fn contains_forbidden_claim5(text: &str) -> bool {
    !scan_claims5(text).is_clean()
}

/// True when the text carries the disclaimer markers: a "does not
/// guarantee" statement and "not financial advice".
#[must_use]
pub fn has_required_disclaimer5(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    lower.contains("does not guarantee") && lower.contains("not financial advice")
}

/// `Ok(())` only when the text has no forbidden claim; otherwise an
/// error listing every finding, one per line, for rewriting.
pub fn ensure_claim_free5(text: &str) -> Result<(), String> {
    let report = scan_claims5(text);
    if report.is_clean() {
        return Ok(());
    }
    let mut message = report.summary_line();
    for finding in &report.findings {
        message.push('\n');
        message.push_str(&finding.to_string());
    }
    Err(message)
}

/// Every reason the text is not publishable; empty means ready.
/// Publishable means claim-free and carrying the disclaimer.
#[must_use]
pub fn publish_blockers5(text: &str) -> Vec<String> {
    let report = scan_claims5(text);
    let mut blockers: Vec<String> = report
        .findings
        .iter()
        .map(|finding| format!("forbidden claim: {finding}"))
        .collect();
    if !report.has_disclaimer {
        blockers.push(format!(
            "missing required disclaimer: {REQUIRED_DISCLAIMER5}"
        ));
    }
    blockers
}

/// Finds every un-negated, word-bounded occurrence of one phrase.
fn scan_phrase5(
    text: &str,
    lower: &str,
    phrase: &str,
    category: ClaimCategory5,
    findings: &mut Vec<ClaimFinding5>,
) {
    if phrase.len() > lower.len() {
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
        if has_word_boundaries5(lower, start, end)
            && !is_negated_before5(lower, start)
            && !is_disclaimed_after5(lower, end)
        {
            findings.push(build_finding5(text, phrase, category, start));
        }
        pos = start.saturating_add(step);
    }
}

/// True when `start..end` sits on word boundaries in `lower`.
fn has_word_boundaries5(lower: &str, start: usize, end: usize) -> bool {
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

/// True when a negation directly precedes the match, as in
/// "no profit guarantee"; an unrelated earlier "not" does not count.
fn is_negated_before5(lower: &str, start: usize) -> bool {
    const ENDINGS: &[&str] = &[
        "does not",
        "is not",
        "will not",
        "cannot",
        "can't",
        "can\u{2019}t",
        "won't",
        "don't",
        "not a",
        "no",
        "not",
        "never",
        "without",
    ];
    let mut lo = start.saturating_sub(48);
    while lo > 0 && !lower.is_char_boundary(lo) {
        lo -= 1;
    }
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

/// True when wording right after the match disclaims it, as in
/// "profit guarantee: none".
fn is_disclaimed_after5(lower: &str, end: usize) -> bool {
    const MARKERS: &[&str] = &[": none", ": no", ": not", "is not", "not made", "none"];
    let mut hi = end.saturating_add(32).min(lower.len());
    while hi < lower.len() && !lower.is_char_boundary(hi) {
        hi += 1;
    }
    let after = lower[end.min(lower.len())..hi].trim_start();
    MARKERS.iter().any(|marker| after.starts_with(marker))
}

/// Builds a finding with line, column, and excerpt filled in.
fn build_finding5(
    text: &str,
    phrase: &str,
    category: ClaimCategory5,
    offset: usize,
) -> ClaimFinding5 {
    let line_start = text[..offset].rfind('\n').map_or(0, |idx| idx + 1);
    let line_end = text[offset..]
        .find('\n')
        .map_or(text.len(), |idx| offset + idx);
    let line = text[line_start..line_end].trim();
    let excerpt = if line.chars().count() > 120 {
        format!("{}...", line.chars().take(117).collect::<String>())
    } else {
        line.to_string()
    };
    ClaimFinding5 {
        phrase: phrase.to_string(),
        category,
        byte_offset: offset,
        byte_len: phrase.len(),
        line_number: text[..offset].matches('\n').count() + 1,
        column: text[line_start..offset].chars().count() + 1,
        excerpt,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn honest_negative_report_with_disclaimer_is_publishable() {
        let report = format!(
            "RSI mean-reversion FAILED the pass gate: out-of-sample \
             return was negative after costs over 47 folds. No profit \
             claim is made.\n{REQUIRED_DISCLAIMER5}"
        );
        let scan = scan_claims5(&report);
        assert!(scan.is_clean(), "unexpected: {:?}", scan.findings);
        assert!(scan.is_publishable());
        assert!(publish_blockers5(&report).is_empty());
        assert!(ensure_claim_free5(&report).is_ok());
    }

    #[test]
    fn guaranteed_profit_flagged_with_location_and_category() {
        let scan = scan_claims5("Summary.\nThis gives guaranteed profit monthly.");
        assert_eq!(scan.findings.len(), 1);
        let finding = &scan.findings[0];
        assert_eq!(finding.phrase, "guaranteed profit");
        assert_eq!(finding.category, ClaimCategory5::ProfitGuarantee);
        assert_eq!(finding.line_number, 2);
        assert_eq!(finding.column, 12);
        assert!(finding.excerpt.contains("guaranteed profit"));
        assert!(scan.summary_line().contains("FAILED"));
    }

    #[test]
    fn matching_is_case_insensitive_across_categories() {
        let scan = scan_claims5("RISK-FREE Returns, 100% Accurate, it WILL PROFIT.");
        assert_eq!(scan.findings.len(), 3);
        assert_eq!(scan.findings[0].category, ClaimCategory5::RiskDenial);
        assert!(contains_forbidden_claim5("double your money"));
        assert_eq!(ClaimCategory5::IncomePromise.as_str(), "income-promise");
    }

    #[test]
    fn negated_disclaimers_are_not_flagged() {
        for text in [
            "Past performance does not guarantee future results.",
            "There is no profit guarantee in this report.",
            "Profits are not guaranteed and trading is not risk-free.",
            "This is not a guaranteed profit scheme.",
            "Profit guarantee: none.",
            "It is not 100% accurate; losses happen.",
        ] {
            let scan = scan_claims5(text);
            assert!(scan.is_clean(), "{text:?} flagged: {:?}", scan.findings);
        }
    }

    #[test]
    fn unrelated_negation_and_overlaps_and_boundaries() {
        let scan = scan_claims5("It is not complicated: guaranteed profit for all.");
        assert_eq!(scan.findings.len(), 1);
        let overlap = scan_claims5("Enjoy risk-free profit today.");
        assert_eq!(overlap.findings.len(), 1);
        assert_eq!(overlap.findings[0].phrase, "risk-free profit");
        assert!(!contains_forbidden_claim5("Notes on risk-freedom."));
        assert!(!contains_forbidden_claim5("Scanned 100% of candles."));
        assert!(contains_forbidden_claim5("You cannot lose with this."));
        assert!(scan_claims5("").is_clean());
        assert_eq!(scan_claims5("বাংলা: guaranteed profit").findings.len(), 1);
    }

    #[test]
    fn missing_disclaimer_blocks_publication() {
        let text = "MA crossover failed the gate after costs.";
        let scan = scan_claims5(text);
        assert!(scan.is_clean() && !scan.is_publishable());
        assert!(scan.summary_line().contains("MISSING"));
        let blockers = publish_blockers5(text);
        assert_eq!(blockers.len(), 1);
        assert!(blockers[0].contains("missing required disclaimer"));
        assert!(has_required_disclaimer5(REQUIRED_DISCLAIMER5));
    }

    #[test]
    fn ensure_claim_free_lists_every_finding() {
        let err = ensure_claim_free5("guaranteed profit and risk-free returns")
            .expect_err("claims must be refused");
        assert!(err.contains("2 forbidden claim(s)"));
        assert!(err.contains("guaranteed profit"));
    }
}
