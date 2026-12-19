//! Step 5 comparison dataset banner model for the GUI.
//!
//! The banner states which recorded dataset the strategy comparison ran
//! on: 12 months of BTCUSDT 15m candles (2025-12-01 to 2026-11-30),
//! 35,040 candles, from the Binance public archive, checksum-verified.
//! Recorded history replayed offline, never live data, no orders placed
//! from it. Results describe this period only and predict nothing; a
//! longer history does not make a strategy profitable. Pure display
//! logic: no I/O, no credentials, no profit or accuracy claims.

/// Source label for the Step 5 recorded dataset.
pub const STEP5_SOURCE_LABEL: &str = "Binance public archive (data.binance.vision)";

/// Symbol of the Step 5 recorded dataset.
pub const STEP5_SYMBOL: &str = "BTCUSDT";

/// Timeframe of the Step 5 recorded dataset.
pub const STEP5_TIMEFRAME: &str = "15m";

/// Period covered by the Step 5 recorded dataset.
pub const STEP5_PERIOD_LABEL: &str = "2025-12-01 to 2026-11-30";

/// Calendar months covered by the Step 5 recorded dataset.
pub const STEP5_MONTHS: usize = 12;

/// Expected candle rows: 365 days at 96 fifteen-minute candles per day.
pub const STEP5_EXPECTED_CANDLES: usize = 35_040;

/// Minutes in one 15m candle, for coverage arithmetic.
pub const MINUTES_PER_CANDLE: usize = 15;

/// Fifteen-minute candles in one day.
pub const CANDLES_PER_DAY: usize = 96;

/// Maximum characters kept from any free-form banner field.
pub const MAX_FIELD_CHARS: usize = 96;

/// Standing reminder shown under the banner rows.
pub const DATASET5_HONESTY_NOTE: &str = concat!(
    "Recorded history replayed offline - not live data, no orders placed. ",
    "Comparison results measure this 12-month period only and predict nothing.",
);

/// One labelled banner row, ready to render as a two-column line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CmpDatasetBanner5Row {
    /// Row label, for example `Source`.
    pub label: &'static str,
    /// Row value, already sanitised for display.
    pub value: String,
}

impl CmpDatasetBanner5Row {
    /// Build a row from a static label and a display value.
    pub fn new(label: &'static str, value: String) -> Self {
        Self { label, value }
    }

    /// The row as one `Label: value` line for plain-text surfaces.
    pub fn line(&self) -> String {
        format!("{}: {}", self.label, self.value)
    }
}

/// Sanitise a banner field: trimmed, one line, length-capped; empty
/// input becomes `unknown` rather than rendering blank.
pub fn sanitize_field5(raw: &str) -> String {
    let cleaned: String = raw
        .trim()
        .chars()
        .map(|ch| if ch == '\n' || ch == '\r' { ' ' } else { ch })
        .take(MAX_FIELD_CHARS)
        .collect();
    let cleaned = cleaned.trim().to_string();
    if cleaned.is_empty() {
        "unknown".to_string()
    } else {
        cleaned
    }
}

/// Format a candle count with thousands separators, e.g. `35,040`.
pub fn format_candle_count5(count: usize) -> String {
    let digits = count.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (index, ch) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

/// Step 5 dataset banner: source, period, months, expected versus
/// loaded candle count, and checksum-verification state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CmpDatasetBanner5 {
    /// Where the candles came from, sanitised for display.
    pub source_label: String,
    /// Traded symbol, sanitised for display.
    pub symbol: String,
    /// Candle timeframe, sanitised for display.
    pub timeframe: String,
    /// Period the dataset covers, sanitised for display.
    pub period_label: String,
    /// Calendar months the dataset is meant to cover.
    pub months: usize,
    /// Candle rows the full dataset should contain.
    pub expected_candles: usize,
    /// Candle rows actually loaded.
    pub loaded_candles: usize,
    /// Whether the downloaded archive passed checksum verification.
    pub checksum_verified: bool,
}

impl Default for CmpDatasetBanner5 {
    /// The Step 5 recorded dataset as integrated by the coordinator.
    fn default() -> Self {
        Self::step5()
    }
}

impl CmpDatasetBanner5 {
    /// Build a banner, sanitising text fields. Checksum starts
    /// unverified; set it only after verification actually ran.
    pub fn new(
        source_label: &str,
        symbol: &str,
        timeframe: &str,
        period_label: &str,
        months: usize,
        expected_candles: usize,
        loaded_candles: usize,
    ) -> Self {
        Self {
            source_label: sanitize_field5(source_label),
            symbol: sanitize_field5(symbol),
            timeframe: sanitize_field5(timeframe),
            period_label: sanitize_field5(period_label),
            months,
            expected_candles,
            loaded_candles,
            checksum_verified: false,
        }
    }

    /// Step 5 banner: Binance public archive, 2025-12-01 to
    /// 2026-11-30, 12 months, 35,040 candles, checksum-verified.
    pub fn step5() -> Self {
        Self::new(
            STEP5_SOURCE_LABEL,
            STEP5_SYMBOL,
            STEP5_TIMEFRAME,
            STEP5_PERIOD_LABEL,
            STEP5_MONTHS,
            STEP5_EXPECTED_CANDLES,
            STEP5_EXPECTED_CANDLES,
        )
        .with_checksum_verified(true)
    }

    /// Copy with the loaded candle count replaced (after counting).
    pub fn with_loaded_candles(mut self, loaded_candles: usize) -> Self {
        self.loaded_candles = loaded_candles;
        self
    }

    /// Return a copy with the checksum-verification flag replaced.
    pub fn with_checksum_verified(mut self, verified: bool) -> Self {
        self.checksum_verified = verified;
        self
    }

    /// Whether any candles are loaded at all.
    pub fn has_candles(&self) -> bool {
        self.loaded_candles > 0
    }

    /// Whether loaded count matches the expected count exactly.
    pub fn matches_expected_count(&self) -> bool {
        self.expected_candles > 0 && self.loaded_candles == self.expected_candles
    }

    /// Candles missing versus expected; zero if met or exceeded.
    pub fn missing_candles(&self) -> usize {
        self.expected_candles.saturating_sub(self.loaded_candles)
    }

    /// Candles loaded beyond expected; zero if not exceeded.
    pub fn surplus_candles(&self) -> usize {
        self.loaded_candles.saturating_sub(self.expected_candles)
    }

    /// Loaded share of expected as a percentage, clamped to
    /// `0.0..=100.0`; zero when no expected count is known.
    pub fn completeness_pct(&self) -> f64 {
        if self.expected_candles == 0 {
            return 0.0;
        }
        let pct = self.loaded_candles as f64 / self.expected_candles as f64 * 100.0;
        pct.clamp(0.0, 100.0)
    }

    /// Complete enough to trust: full count, checksum verified,
    /// months stated, no provenance field degraded to `unknown`.
    pub fn is_complete(&self) -> bool {
        self.matches_expected_count()
            && self.checksum_verified
            && self.months > 0
            && [&self.source_label, &self.symbol, &self.period_label]
                .iter()
                .all(|field| field.as_str() != "unknown")
    }

    /// Approximate coverage in days, assuming contiguous 15m
    /// candles. Display estimate only; gaps lengthen the true span.
    pub fn approx_coverage_days(&self) -> f64 {
        (self.loaded_candles * MINUTES_PER_CANDLE) as f64 / (24.0 * 60.0)
    }

    /// Loaded count label, e.g. `35,040 candles`.
    pub fn loaded_label(&self) -> String {
        if self.loaded_candles == 1 {
            "1 candle".to_string()
        } else {
            format!("{} candles", format_candle_count5(self.loaded_candles))
        }
    }

    /// Months label, e.g. `12 months`.
    pub fn months_label(&self) -> String {
        if self.months == 1 {
            "1 month".to_string()
        } else {
            format!("{} months", self.months)
        }
    }

    /// Checksum badge, never implying verification that did not run.
    pub fn checksum_badge(&self) -> &'static str {
        if self.checksum_verified {
            "checksum-verified"
        } else {
            "checksum NOT verified"
        }
    }

    /// Headline naming dataset kind, symbol, timeframe, months.
    pub fn headline(&self) -> String {
        format!(
            "RECORDED DATASET - {} {} strategy comparison, {}",
            self.symbol,
            self.timeframe,
            self.months_label()
        )
    }

    /// Banner rows in display order.
    pub fn rows(&self) -> Vec<CmpDatasetBanner5Row> {
        vec![
            CmpDatasetBanner5Row::new("Source", self.source_label.clone()),
            CmpDatasetBanner5Row::new("Period", self.period_label.clone()),
            CmpDatasetBanner5Row::new("Months", self.months_label()),
            CmpDatasetBanner5Row::new(
                "Candles",
                format!(
                    "{} of {} expected ({:.1}%)",
                    self.loaded_label(),
                    format_candle_count5(self.expected_candles),
                    self.completeness_pct()
                ),
            ),
            CmpDatasetBanner5Row::new(
                "Coverage",
                format!(
                    "~{:.0} days of {} candles",
                    self.approx_coverage_days(),
                    self.timeframe
                ),
            ),
            CmpDatasetBanner5Row::new("Integrity", self.checksum_badge().to_string()),
        ]
    }

    /// Warnings to surface next to the banner; empty when complete.
    pub fn warnings(&self) -> Vec<String> {
        let mut warnings = Vec::new();
        if !self.has_candles() {
            warnings.push("No candles loaded - comparison cannot run.".to_string());
        } else if self.missing_candles() > 0 {
            warnings.push(format!(
                "Dataset incomplete: {} candles missing of {} expected.",
                format_candle_count5(self.missing_candles()),
                format_candle_count5(self.expected_candles)
            ));
        } else if self.surplus_candles() > 0 {
            warnings.push(format!(
                "Dataset has {} candles beyond the expected {} - check the period.",
                format_candle_count5(self.surplus_candles()),
                format_candle_count5(self.expected_candles)
            ));
        }
        if !self.checksum_verified {
            warnings
                .push("Archive checksum not verified - treat results as unverified.".to_string());
        }
        if self.source_label == "unknown" || self.period_label == "unknown" {
            warnings
                .push("Dataset provenance incomplete - treat results as unverified.".to_string());
        }
        warnings
    }

    /// Display lines: headline, rows, honesty note, warnings.
    pub fn lines(&self) -> Vec<String> {
        let mut lines = vec![self.headline()];
        lines.extend(self.rows().iter().map(CmpDatasetBanner5Row::line));
        lines.push(DATASET5_HONESTY_NOTE.to_string());
        lines.extend(self.warnings());
        lines
    }

    /// The banner as one multi-line string, for plain-text surfaces.
    pub fn render_text(&self) -> String {
        self.lines().join("\n")
    }

    /// Single-sentence label for screen readers and tooltips.
    pub fn accessibility_label(&self) -> String {
        format!(
            "Recorded dataset, {} {}, period {}, {}, {}, source {}, {}. {}",
            self.symbol,
            self.timeframe,
            self.period_label,
            self.months_label(),
            self.loaded_label(),
            self.source_label,
            self.checksum_badge(),
            DATASET5_HONESTY_NOTE,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn step5_banner_states_source_period_months_and_candles() {
        let banner = CmpDatasetBanner5::step5();
        assert_eq!(banner.source_label, STEP5_SOURCE_LABEL);
        assert_eq!(banner.period_label, "2025-12-01 to 2026-11-30");
        assert_eq!(banner.months, 12);
        assert_eq!(banner.expected_candles, 35_040);
        assert_eq!(banner.loaded_candles, 35_040);
        assert!(banner.checksum_verified);
        assert!(banner.is_complete());
        assert!(banner.warnings().is_empty());
        assert_eq!(
            banner.headline(),
            "RECORDED DATASET - BTCUSDT 15m strategy comparison, 12 months"
        );
        // 365 days (2025-12-01..2026-11-30) at 96 candles per day.
        assert_eq!(STEP5_EXPECTED_CANDLES, 365 * CANDLES_PER_DAY);
        assert!((banner.approx_coverage_days() - 365.0).abs() < 1e-9);
        assert!((banner.completeness_pct() - 100.0).abs() < 1e-9);
    }

    #[test]
    fn rows_are_labelled_in_display_order() {
        let rows = CmpDatasetBanner5::step5().rows();
        let labels: Vec<&str> = rows.iter().map(|row| row.label).collect();
        assert_eq!(
            labels,
            [
                "Source",
                "Period",
                "Months",
                "Candles",
                "Coverage",
                "Integrity"
            ]
        );
        assert_eq!(
            rows[0].line(),
            "Source: Binance public archive (data.binance.vision)"
        );
        assert_eq!(rows[2].value, "12 months");
        assert_eq!(rows[3].value, "35,040 candles of 35,040 expected (100.0%)");
        assert_eq!(rows[4].value, "~365 days of 15m candles");
        assert_eq!(rows[5].value, "checksum-verified");
        assert_eq!(format_candle_count5(0), "0");
        assert_eq!(format_candle_count5(999), "999");
        assert_eq!(format_candle_count5(1_000), "1,000");
        assert_eq!(format_candle_count5(1_234_567), "1,234,567");
        let single = CmpDatasetBanner5::default().with_loaded_candles(1);
        assert_eq!(single.loaded_label(), "1 candle");
    }

    #[test]
    fn short_dataset_warns_with_missing_count() {
        let banner = CmpDatasetBanner5::step5().with_loaded_candles(35_040 - 96);
        assert!(!banner.matches_expected_count());
        assert!(!banner.is_complete());
        assert_eq!(banner.missing_candles(), 96);
        assert_eq!(banner.surplus_candles(), 0);
        assert!(banner.completeness_pct() < 100.0);
        assert!(banner.warnings()[0].contains("96 candles missing"));
    }

    #[test]
    fn surplus_and_empty_datasets_warn() {
        let surplus = CmpDatasetBanner5::step5().with_loaded_candles(35_040 + 96);
        assert_eq!(surplus.surplus_candles(), 96);
        assert!((surplus.completeness_pct() - 100.0).abs() < 1e-9);
        assert!(surplus.warnings()[0].contains("beyond the expected"));
        let empty = CmpDatasetBanner5::step5().with_loaded_candles(0);
        assert!(!empty.has_candles());
        assert!(empty.warnings()[0].contains("cannot run"));
        assert!(empty.render_text().contains("0 candles"));
    }

    #[test]
    fn unverified_checksum_is_never_implied_verified() {
        let banner = CmpDatasetBanner5::step5().with_checksum_verified(false);
        assert_eq!(banner.checksum_badge(), "checksum NOT verified");
        assert!(!banner.is_complete());
        assert!(banner.warnings().iter().any(|w| w.contains("not verified")));
        // A freshly built banner also starts unverified.
        let fresh = CmpDatasetBanner5::new("s", "BTCUSDT", "15m", "p", 12, 10, 10);
        assert!(!fresh.checksum_verified);
    }

    #[test]
    fn malformed_fields_degrade_to_unknown_with_warning() {
        let banner = CmpDatasetBanner5::new("", "BTCUSDT", "15m", "\n", 12, 10, 10);
        assert_eq!(banner.source_label, "unknown");
        assert_eq!(banner.period_label, "unknown");
        assert!(!banner.is_complete());
        assert!(banner.warnings().iter().any(|w| w.contains("provenance")));
        assert_eq!(sanitize_field5("a\nb"), "a b");
        let long = "x".repeat(MAX_FIELD_CHARS + 10);
        assert_eq!(sanitize_field5(&long).chars().count(), MAX_FIELD_CHARS);
    }

    #[test]
    fn honesty_note_never_claims_live_or_predictive() {
        let banner = CmpDatasetBanner5::default();
        let text = banner.render_text();
        assert!(text.contains("not live data"));
        assert!(text.contains("no orders placed"));
        assert!(text.contains("predict nothing"));
        assert!(banner.accessibility_label().contains("12 months"));
        assert!(banner.accessibility_label().contains("35,040 candles"));
        // Headline + 6 rows + honesty note, no warnings when complete.
        assert_eq!(banner.lines().len(), 8);
    }
}
