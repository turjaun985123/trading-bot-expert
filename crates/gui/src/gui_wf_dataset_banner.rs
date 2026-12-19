//! Recorded-dataset banner model for the walk-forward GUI view.
//!
//! The banner states, in plain rows, where the walk-forward candles came
//! from, which period they cover, and how many rows were loaded. The
//! Step 4 dataset is real recorded BTCUSDT 15m history from the public
//! Binance archive (`data.binance.vision`), integrated as
//! `data/btcusdt_15m_recorded.csv`: 8,736 candles covering Sep-Nov 2026.
//! It is recorded history replayed offline, never live market data, and
//! no orders are placed from it. Past recorded performance, good or bad,
//! is a measurement of that period only and predicts nothing.
//!
//! This module is pure display logic: no file or network I/O, no
//! credentials, and no profit or accuracy claims.

/// Public archive the recorded candles were downloaded from.
pub const RECORDED_SOURCE: &str = "data.binance.vision (public archive)";

/// Repository-relative path of the integrated recorded dataset.
pub const RECORDED_FILE: &str = "data/btcusdt_15m_recorded.csv";

/// Symbol of the Step 4 recorded dataset.
pub const RECORDED_SYMBOL: &str = "BTCUSDT";

/// Timeframe of the Step 4 recorded dataset.
pub const RECORDED_TIMEFRAME: &str = "15m";

/// Period covered by the Step 4 recorded dataset, as labelled by the
/// coordinator. Exact first/last timestamps belong to the data file
/// itself and are not guessed here.
pub const RECORDED_PERIOD: &str = "Sep-Nov 2026";

/// Candle rows in the Step 4 recorded dataset.
pub const RECORDED_ROW_COUNT: usize = 8_736;

/// Minutes in one 15m candle, for coverage arithmetic.
pub const MINUTES_PER_CANDLE: usize = 15;

/// Maximum characters kept from any free-form banner field.
pub const MAX_FIELD_CHARS: usize = 96;

/// Standing reminder shown under the banner rows.
pub const DATASET_HONESTY_NOTE: &str = concat!(
    "Recorded history replayed offline - not live data, no orders placed. ",
    "Walk-forward results measure this period only and predict nothing.",
);

/// One labelled row of the dataset banner, ready to render as a
/// two-column line in the GUI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DatasetBannerRow {
    /// Row label, for example `Source`.
    pub label: &'static str,
    /// Row value, already sanitised for display.
    pub value: String,
}

impl DatasetBannerRow {
    /// Build a row from a static label and a display value.
    pub fn new(label: &'static str, value: String) -> Self {
        Self { label, value }
    }

    /// The row as one `Label: value` line for plain-text surfaces.
    pub fn line(&self) -> String {
        format!("{}: {}", self.label, self.value)
    }
}

/// Sanitise a free-form banner field: trimmed, flattened to one line,
/// and length-capped so it cannot break the banner layout. Empty input
/// becomes `unknown` rather than rendering blank.
pub fn sanitize_field(raw: &str) -> String {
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

/// Format a row count with thousands separators, for example `8,736`.
pub fn format_row_count(rows: usize) -> String {
    let digits = rows.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (index, ch) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

/// The recorded-dataset banner: source, file, symbol, timeframe, period,
/// and loaded row count for the walk-forward view.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WfDatasetBanner {
    /// Where the candles came from, sanitised for display.
    pub source: String,
    /// Dataset file path, sanitised for display.
    pub file: String,
    /// Traded symbol, sanitised for display.
    pub symbol: String,
    /// Candle timeframe, sanitised for display.
    pub timeframe: String,
    /// Period the dataset covers, sanitised for display.
    pub period: String,
    /// Candle rows actually loaded.
    pub row_count: usize,
}

impl Default for WfDatasetBanner {
    /// The Step 4 recorded dataset as integrated by the coordinator.
    fn default() -> Self {
        Self::recorded_step4()
    }
}

impl WfDatasetBanner {
    /// Build a banner, sanitising every text field for display.
    pub fn new(
        source: &str,
        file: &str,
        symbol: &str,
        timeframe: &str,
        period: &str,
        row_count: usize,
    ) -> Self {
        Self {
            source: sanitize_field(source),
            file: sanitize_field(file),
            symbol: sanitize_field(symbol),
            timeframe: sanitize_field(timeframe),
            period: sanitize_field(period),
            row_count,
        }
    }

    /// Banner for the Step 4 recorded BTCUSDT 15m dataset: public-archive
    /// source, Sep-Nov 2026, 8,736 candle rows.
    pub fn recorded_step4() -> Self {
        Self::new(
            RECORDED_SOURCE,
            RECORDED_FILE,
            RECORDED_SYMBOL,
            RECORDED_TIMEFRAME,
            RECORDED_PERIOD,
            RECORDED_ROW_COUNT,
        )
    }

    /// Return a copy with the loaded row count replaced, for example
    /// after the CSV is actually read and counted.
    pub fn with_row_count(mut self, row_count: usize) -> Self {
        self.row_count = row_count;
        self
    }

    /// Whether any candle rows are loaded at all.
    pub fn has_rows(&self) -> bool {
        self.row_count > 0
    }

    /// Whether the banner is complete enough to trust at a glance: rows
    /// loaded and no field degraded to `unknown`.
    pub fn is_complete(&self) -> bool {
        self.has_rows()
            && [&self.source, &self.file, &self.symbol, &self.period]
                .iter()
                .all(|field| field.as_str() != "unknown")
    }

    /// Approximate calendar coverage in days, assuming contiguous 15m
    /// candles. An estimate for display only; gaps in the file would
    /// make the true span longer.
    pub fn approx_coverage_days(&self) -> f64 {
        (self.row_count * MINUTES_PER_CANDLE) as f64 / (24.0 * 60.0)
    }

    /// Row count with thousands separators and correct singular/plural
    /// wording, for example `8,736 candles`.
    pub fn row_count_label(&self) -> String {
        if self.row_count == 1 {
            "1 candle".to_string()
        } else {
            format!("{} candles", format_row_count(self.row_count))
        }
    }

    /// Banner headline naming the dataset kind, symbol, and timeframe.
    pub fn headline(&self) -> String {
        format!(
            "RECORDED DATASET - {} {} walk-forward",
            self.symbol, self.timeframe
        )
    }

    /// The banner rows in display order: source, file, period, rows,
    /// and approximate coverage.
    pub fn rows(&self) -> Vec<DatasetBannerRow> {
        vec![
            DatasetBannerRow::new("Source", self.source.clone()),
            DatasetBannerRow::new("File", self.file.clone()),
            DatasetBannerRow::new("Period", self.period.clone()),
            DatasetBannerRow::new("Rows", self.row_count_label()),
            DatasetBannerRow::new(
                "Coverage",
                format!(
                    "~{:.0} days of {} candles",
                    self.approx_coverage_days(),
                    self.timeframe
                ),
            ),
        ]
    }

    /// Warnings the GUI should surface next to the banner, empty when
    /// the dataset looks complete.
    pub fn warnings(&self) -> Vec<String> {
        let mut warnings = Vec::new();
        if !self.has_rows() {
            warnings.push("No candle rows loaded - walk-forward cannot run.".to_string());
        }
        if self.source == "unknown" || self.period == "unknown" {
            warnings
                .push("Dataset provenance incomplete - treat results as unverified.".to_string());
        }
        warnings
    }

    /// The banner as display lines: headline, labelled rows, honesty
    /// note, then any warnings.
    pub fn lines(&self) -> Vec<String> {
        let mut lines = vec![self.headline()];
        lines.extend(self.rows().iter().map(DatasetBannerRow::line));
        lines.push(DATASET_HONESTY_NOTE.to_string());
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
            "Recorded dataset, {} {}, period {}, {}, source {}. {}",
            self.symbol,
            self.timeframe,
            self.period,
            self.row_count_label(),
            self.source,
            DATASET_HONESTY_NOTE,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn step4_banner_states_source_period_and_rows() {
        let banner = WfDatasetBanner::recorded_step4();
        assert_eq!(banner.source, RECORDED_SOURCE);
        assert_eq!(banner.file, "data/btcusdt_15m_recorded.csv");
        assert_eq!(banner.period, "Sep-Nov 2026");
        assert_eq!(banner.row_count, 8_736);
        assert_eq!(
            banner.headline(),
            "RECORDED DATASET - BTCUSDT 15m walk-forward"
        );
        assert!(banner.is_complete());
        assert!(banner.warnings().is_empty());
    }

    #[test]
    fn rows_are_labelled_in_display_order() {
        let rows = WfDatasetBanner::recorded_step4().rows();
        let labels: Vec<&str> = rows.iter().map(|row| row.label).collect();
        assert_eq!(labels, ["Source", "File", "Period", "Rows", "Coverage"]);
        assert_eq!(
            rows[0].line(),
            "Source: data.binance.vision (public archive)"
        );
        assert_eq!(rows[2].value, "Sep-Nov 2026");
        assert_eq!(rows[3].value, "8,736 candles");
        assert_eq!(rows[4].value, "~91 days of 15m candles");
    }

    #[test]
    fn row_count_formatting_groups_thousands() {
        assert_eq!(format_row_count(0), "0");
        assert_eq!(format_row_count(999), "999");
        assert_eq!(format_row_count(1_000), "1,000");
        assert_eq!(format_row_count(8_736), "8,736");
        assert_eq!(format_row_count(1_234_567), "1,234,567");
        let single = WfDatasetBanner::default().with_row_count(1);
        assert_eq!(single.row_count_label(), "1 candle");
    }

    #[test]
    fn coverage_estimate_matches_contiguous_15m_candles() {
        let banner = WfDatasetBanner::recorded_step4();
        assert!((banner.approx_coverage_days() - 91.0).abs() < 1e-9);
        let one_day = banner.with_row_count(96);
        assert!((one_day.approx_coverage_days() - 1.0).abs() < 1e-9);
    }

    #[test]
    fn empty_dataset_warns_and_is_incomplete() {
        let banner = WfDatasetBanner::recorded_step4().with_row_count(0);
        assert!(!banner.has_rows());
        assert!(!banner.is_complete());
        assert_eq!(banner.warnings().len(), 1);
        assert!(banner.warnings()[0].contains("cannot run"));
        assert!(banner.render_text().contains("0 candles"));
    }

    #[test]
    fn malformed_fields_degrade_to_unknown_with_warning() {
        let banner = WfDatasetBanner::new("", "  ", "BTCUSDT", "15m", "\n", 10);
        assert_eq!(banner.source, "unknown");
        assert_eq!(banner.file, "unknown");
        assert_eq!(banner.period, "unknown");
        assert!(!banner.is_complete());
        assert!(banner.warnings().iter().any(|w| w.contains("unverified")));
        assert_eq!(sanitize_field("a\nb"), "a b");
        let long = "x".repeat(MAX_FIELD_CHARS + 10);
        assert_eq!(sanitize_field(&long).chars().count(), MAX_FIELD_CHARS);
    }

    #[test]
    fn honesty_note_never_claims_live_or_predictive() {
        let banner = WfDatasetBanner::default();
        let text = banner.render_text();
        assert!(text.contains("not live data"));
        assert!(text.contains("no orders placed"));
        assert!(text.contains("predict nothing"));
        assert!(banner.accessibility_label().contains("Sep-Nov 2026"));
        assert!(banner.accessibility_label().contains("8,736 candles"));
        // Headline + 5 rows + honesty note, no warnings when complete.
        assert_eq!(banner.lines().len(), 7);
    }
}
