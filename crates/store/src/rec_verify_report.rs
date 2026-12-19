//! Verification report for a recorded candle dataset.
//!
//! Before a recorded dataset (e.g. the BTCUSDT 15m file under `data/`)
//! is trusted as backtest / walk-forward input, a run should state what
//! was checked: row count, gap-free timestamps at the expected interval,
//! duplicates / ordering, and whether the file digest matched.
//! [`VerifyReport::render`] emits that as stable `key: value` lines for
//! logs and diffing; [`VerifyReport::from_timestamps`] derives the gap,
//! duplicate and ordering counts from bar open times, while the caller
//! owns hashing and fills in the digest fields.
//!
//! Honest limits: `PASS` means internally consistent and unchanged —
//! nothing about whether prices are correct or useful for trading.
//! Digest comparison is string equality; strength is the caller's digest.

use std::fmt::Write as _;

/// One break in an otherwise regular timestamp series.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Gap {
    pub after_ms: i64,     // last bar before break
    pub before_ms: i64,    // first bar after break
    pub missing_bars: u64, // empty interval slots between
}

/// Overall outcome of a verification, worst finding wins.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Pass, // clean and digest matched
    Warn, // gaps or digest unchecked
    Fail, // empty/mismatch/duplicates/disorder/wrong count
}

impl Verdict {
    /// Upper-case label used in rendered output.
    pub fn label(self) -> &'static str {
        match self {
            Verdict::Pass => "PASS",
            Verdict::Warn => "WARN",
            Verdict::Fail => "FAIL",
        }
    }
}

/// Facts gathered while verifying one recorded dataset.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifyReport {
    pub dataset_label: String,         // e.g. file name
    pub rows: u64,                     // data rows, header excluded
    pub expected_rows: Option<u64>,    // caller's expectation
    pub first_ms: Option<i64>,         // first bar open time
    pub last_ms: Option<i64>,          // last bar open time
    pub interval_ms: i64,              // expected bar spacing
    pub gaps: Vec<Gap>,                // breaks, in file order
    pub duplicate_rows: u64,           // repeated timestamps
    pub out_of_order_rows: u64,        // decreasing timestamps
    pub hash_expected: Option<String>, // recorded digest
    pub hash_actual: Option<String>,   // digest of file read
}

impl VerifyReport {
    /// An empty report for `dataset_label` at `interval_ms` spacing.
    pub fn new(dataset_label: impl Into<String>, interval_ms: i64) -> Self {
        VerifyReport {
            dataset_label: dataset_label.into(),
            rows: 0,
            expected_rows: None,
            first_ms: None,
            last_ms: None,
            interval_ms,
            gaps: Vec::new(),
            duplicate_rows: 0,
            out_of_order_rows: 0,
            hash_expected: None,
            hash_actual: None,
        }
    }

    /// Build a report from bar open times in file order: over-interval
    /// steps record a [`Gap`], equal steps duplicates, decreasing steps
    /// out-of-order. Non-positive interval disables gap detection.
    pub fn from_timestamps(
        dataset_label: impl Into<String>,
        timestamps_ms: &[i64],
        interval_ms: i64,
    ) -> Self {
        let mut report = VerifyReport::new(dataset_label, interval_ms);
        report.rows = timestamps_ms.len() as u64;
        report.first_ms = timestamps_ms.first().copied();
        report.last_ms = timestamps_ms.last().copied();
        for pair in timestamps_ms.windows(2) {
            let (prev, next) = (pair[0], pair[1]);
            match next.cmp(&prev) {
                std::cmp::Ordering::Equal => report.duplicate_rows += 1,
                std::cmp::Ordering::Less => report.out_of_order_rows += 1,
                std::cmp::Ordering::Greater => {
                    if interval_ms > 0 && next - prev > interval_ms {
                        // Whole interval slots strictly between the bars.
                        let missing = ((next - prev - 1) / interval_ms) as u64;
                        report.gaps.push(Gap {
                            after_ms: prev,
                            before_ms: next,
                            missing_bars: missing,
                        });
                    }
                }
            }
        }
        report
    }

    /// Record the expected and actual digests (either may be `None`).
    pub fn with_hashes(mut self, expected: Option<String>, actual: Option<String>) -> Self {
        self.hash_expected = expected;
        self.hash_actual = actual;
        self
    }

    /// Record the row count the caller expected.
    pub fn with_expected_rows(mut self, expected_rows: u64) -> Self {
        self.expected_rows = Some(expected_rows);
        self
    }

    /// `Some(true/false)` if both digests present (case-insensitive,
    /// whitespace ignored), else `None`.
    pub fn hash_ok(&self) -> Option<bool> {
        match (&self.hash_expected, &self.hash_actual) {
            (Some(e), Some(a)) => Some(e.trim().eq_ignore_ascii_case(a.trim())),
            _ => None,
        }
    }

    /// Total bars missing across all gaps.
    pub fn total_missing_bars(&self) -> u64 {
        self.gaps.iter().map(|gap| gap.missing_bars).sum()
    }

    /// Fraction of interval slots in `[first, last]` holding a row
    /// (`None` if span/interval unknown, capped at `1.0`).
    pub fn coverage_ratio(&self) -> Option<f64> {
        let (first, last) = (self.first_ms?, self.last_ms?);
        if self.interval_ms <= 0 || last < first {
            return None;
        }
        let slots = ((last - first) / self.interval_ms) as u64 + 1;
        if slots == 0 {
            return None;
        }
        Some((self.rows as f64 / slots as f64).min(1.0))
    }

    /// Worst-finding verdict; see [`Verdict`] for the rules.
    pub fn verdict(&self) -> Verdict {
        let row_count_wrong = matches!(self.expected_rows, Some(e) if e != self.rows);
        if self.rows == 0
            || self.hash_ok() == Some(false)
            || self.duplicate_rows > 0
            || self.out_of_order_rows > 0
            || row_count_wrong
        {
            Verdict::Fail
        } else if !self.gaps.is_empty() || self.hash_ok().is_none() {
            Verdict::Warn
        } else {
            Verdict::Pass
        }
    }

    /// Render as stable `key: value` lines; gap lines indent under
    /// the `gaps:` summary, one per gap.
    pub fn render(&self) -> String {
        let mut out = String::new();
        let _ = writeln!(out, "dataset: {}", self.dataset_label);
        let rows = match self.expected_rows {
            Some(e) => format!("{} (expected {e})", self.rows),
            None => self.rows.to_string(),
        };
        let _ = writeln!(out, "rows: {rows}");
        let range = match (self.first_ms, self.last_ms) {
            (Some(f), Some(l)) => format!("{f}..{l}"),
            _ => "none".to_string(),
        };
        let _ = writeln!(out, "range_ms: {range}");
        let _ = writeln!(out, "interval_ms: {}", self.interval_ms);
        let coverage = match self.coverage_ratio() {
            Some(r) => format!("{r:.4}"),
            None => "unknown".to_string(),
        };
        let _ = writeln!(out, "coverage: {coverage}");
        let _ = writeln!(
            out,
            "gaps: {} (missing_bars: {})",
            self.gaps.len(),
            self.total_missing_bars(),
        );
        for gap in &self.gaps {
            let _ = writeln!(
                out,
                "  gap after={} before={} missing={}",
                gap.after_ms, gap.before_ms, gap.missing_bars,
            );
        }
        let _ = writeln!(out, "duplicates: {}", self.duplicate_rows);
        let _ = writeln!(out, "out_of_order: {}", self.out_of_order_rows);
        let _ = writeln!(out, "hash: {}", self.hash_line());
        let _ = writeln!(out, "verdict: {}", self.verdict().label());
        out
    }

    /// One-line digest summary: `ok`, `mismatch`, or `not_checked`,
    /// with shortened digests when available.
    fn hash_line(&self) -> String {
        let expected = shorten(self.hash_expected.as_deref().unwrap_or_default());
        let actual = shorten(self.hash_actual.as_deref().unwrap_or_default());
        match self.hash_ok() {
            Some(true) => format!("ok ({actual})"),
            Some(false) => format!("mismatch (expected {expected}, actual {actual})"),
            None => "not_checked".to_string(),
        }
    }
}

/// First 16 characters of a digest, plus an ellipsis marker if cut.
fn shorten(digest: &str) -> String {
    let digest = digest.trim();
    if digest.chars().count() > 16 {
        let head: String = digest.chars().take(16).collect();
        format!("{head}...")
    } else {
        digest.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const M15: i64 = 900_000;

    fn clean() -> VerifyReport {
        let stamps: Vec<i64> = (0..96).map(|i| i * M15).collect();
        VerifyReport::from_timestamps("btcusdt_15m_recorded.csv", &stamps, M15)
            .with_expected_rows(96)
            .with_hashes(
                Some("abcdef0123456789".to_string()),
                Some("ABCDEF0123456789".to_string()),
            )
    }

    #[test]
    fn clean_dataset_passes_and_renders() {
        let report = clean();
        assert_eq!(report.verdict(), Verdict::Pass);
        assert_eq!(report.hash_ok(), Some(true));
        let text = report.render();
        assert!(text.contains("rows: 96 (expected 96)"));
        assert!(text.contains("gaps: 0 (missing_bars: 0)"));
        assert!(text.contains("hash: ok (ABCDEF0123456789)"));
        assert!(text.contains("verdict: PASS"));
    }

    #[test]
    fn gap_is_detected_counted_and_rendered() {
        // Bars at 0, 15m, then a jump over two slots to 60m.
        let stamps = [0, M15, 4 * M15, 5 * M15];
        let report = VerifyReport::from_timestamps("gapped.csv", &stamps, M15);
        assert_eq!(report.gaps.len(), 1);
        assert_eq!(report.gaps[0].missing_bars, 2);
        assert_eq!(report.total_missing_bars(), 2);
        assert_eq!(report.verdict(), Verdict::Warn);
        let text = report.render();
        assert!(text.contains("gaps: 1 (missing_bars: 2)"));
        assert!(text.contains(&format!("  gap after={} before={} missing=2", M15, 4 * M15)));
    }

    #[test]
    fn hash_mismatch_fails_and_shows_both_sides() {
        let report = clean().with_hashes(Some("aaaa".to_string()), Some("bbbb".to_string()));
        assert_eq!(report.hash_ok(), Some(false));
        assert_eq!(report.verdict(), Verdict::Fail);
        assert!(report
            .render()
            .contains("hash: mismatch (expected aaaa, actual bbbb)"));
    }

    #[test]
    fn unchecked_hash_warns_instead_of_passing() {
        let stamps = [0, M15, 2 * M15];
        let report = VerifyReport::from_timestamps("nohash.csv", &stamps, M15);
        assert_eq!(report.hash_ok(), None);
        assert_eq!(report.verdict(), Verdict::Warn);
        assert!(report.render().contains("hash: not_checked"));
    }

    #[test]
    fn duplicates_and_disorder_fail() {
        let stamps = [0, M15, M15, 0, 2 * M15];
        let report = VerifyReport::from_timestamps("messy.csv", &stamps, M15);
        assert_eq!(report.duplicate_rows, 1);
        assert_eq!(report.out_of_order_rows, 1);
        assert_eq!(report.verdict(), Verdict::Fail);
        let text = report.render();
        assert!(text.contains("duplicates: 1"));
        assert!(text.contains("out_of_order: 1"));
    }

    #[test]
    fn empty_and_wrong_row_count_fail() {
        let empty = VerifyReport::from_timestamps("empty.csv", &[], M15);
        assert_eq!(empty.verdict(), Verdict::Fail);
        assert!(empty.render().contains("range_ms: none"));
        assert!(empty.render().contains("coverage: unknown"));

        let short = clean().with_expected_rows(8_736);
        assert_eq!(short.verdict(), Verdict::Fail);
        assert!(short.render().contains("rows: 96 (expected 8736)"));
    }

    #[test]
    fn coverage_reflects_missing_slots() {
        // 4 rows spread over 6 slots.
        let stamps = [0, M15, 4 * M15, 5 * M15];
        let report = VerifyReport::from_timestamps("sparse.csv", &stamps, M15);
        let ratio = report.coverage_ratio().expect("span known");
        assert!((ratio - 4.0 / 6.0).abs() < 1e-9);
        assert!(report.render().contains("coverage: 0.6667"));

        let full = clean().coverage_ratio().expect("span known");
        assert!((full - 1.0).abs() < 1e-9);
    }

    #[test]
    fn long_digests_are_shortened_in_render() {
        let long = "0123456789abcdef".repeat(4);
        let report = clean().with_hashes(Some(long.clone()), Some(long));
        assert!(report
            .render()
            .contains("hash: ok (0123456789abcdef...)"));
    }
}
