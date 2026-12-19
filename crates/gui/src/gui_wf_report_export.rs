//! Walk-forward report export format choice model (plain text vs CSV).
//!
//! Pure view-model for the export dialog: which format is selected, how
//! each option is labelled, what file name and content type the export
//! will use, and how the honesty disclaimer is embedded in each format.
//! Rendering the report body and writing the file belong to other layers.
//!
//! Both formats carry the same measured out-of-sample (OOS) numbers; the
//! choice only changes presentation. Text suits reading and pasting into
//! notes, CSV suits spreadsheets and further analysis. Neither format
//! makes a simulated result more predictive: the disclaimer travels with
//! every export and cannot be switched off in this model.

/// Default file-name stem when the user supplies nothing usable.
pub const DEFAULT_EXPORT_STEM: &str = "walk-forward-report";

/// Maximum length of a sanitized file-name stem, in characters.
pub const MAX_STEM_CHARS: usize = 64;

/// Disclaimer embedded in every exported walk-forward report.
pub const EXPORT_DISCLAIMER: &str = "Simulated out-of-sample backtest on recorded \
    data; parameters were selected on training folds only. Past simulated \
    results do not predict future returns and are not a profit claim.";

/// A report export format offered by the GUI.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ExportFormat {
    /// Human-readable plain text (`.txt`).
    #[default]
    Text,
    /// Comma-separated values for spreadsheets (`.csv`).
    Csv,
}

impl ExportFormat {
    /// Every format, in display order.
    pub const ALL: [ExportFormat; 2] = [ExportFormat::Text, ExportFormat::Csv];

    /// Short label for radio buttons and menus.
    pub fn label(self) -> &'static str {
        match self {
            ExportFormat::Text => "Plain text",
            ExportFormat::Csv => "CSV",
        }
    }

    /// One-line explanation shown under the label.
    pub fn description(self) -> &'static str {
        match self {
            ExportFormat::Text => "Readable report for notes and sharing",
            ExportFormat::Csv => "Rows for spreadsheets and further analysis",
        }
    }

    /// File extension without the dot.
    pub fn extension(self) -> &'static str {
        match self {
            ExportFormat::Text => "txt",
            ExportFormat::Csv => "csv",
        }
    }

    /// MIME content type for save dialogs and clipboard offers.
    pub fn content_type(self) -> &'static str {
        match self {
            ExportFormat::Text => "text/plain; charset=utf-8",
            ExportFormat::Csv => "text/csv; charset=utf-8",
        }
    }

    /// Stable lowercase name for logs, settings, and tests.
    pub fn as_str(self) -> &'static str {
        match self {
            ExportFormat::Text => "text",
            ExportFormat::Csv => "csv",
        }
    }

    /// The other format; used by a two-way toggle control.
    pub fn toggled(self) -> Self {
        match self {
            ExportFormat::Text => ExportFormat::Csv,
            ExportFormat::Csv => ExportFormat::Text,
        }
    }

    /// Parses a format name or extension, case-insensitively.
    ///
    /// Accepts `text`, `txt`, `plain`, `csv`, and `comma-separated`,
    /// with or without a leading dot. Anything else returns `None`.
    pub fn parse(value: &str) -> Option<Self> {
        let normalized = value.trim().trim_start_matches('.').to_ascii_lowercase();
        match normalized.as_str() {
            "text" | "txt" | "plain" => Some(ExportFormat::Text),
            "csv" | "comma-separated" => Some(ExportFormat::Csv),
            _ => None,
        }
    }

    /// Infers the format from a file name's extension, if recognized.
    pub fn from_file_name(file_name: &str) -> Option<Self> {
        let (_, extension) = file_name.trim().rsplit_once('.')?;
        Self::parse(extension)
    }

    /// The disclaimer as it appears at the top of an export in this
    /// format: plain for text, `#`-commented so CSV parsers can skip it.
    pub fn disclaimer_line(self) -> String {
        match self {
            ExportFormat::Text => EXPORT_DISCLAIMER.to_string(),
            ExportFormat::Csv => format!("# {EXPORT_DISCLAIMER}"),
        }
    }
}

/// One display-ready option row in the export dialog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportOption {
    /// Format this row selects.
    pub format: ExportFormat,
    /// Short label, for example `CSV`.
    pub label: String,
    /// One-line explanation of the format.
    pub description: String,
    /// File extension with dot, for example `.csv`.
    pub extension_label: String,
    /// Whether this row is the current selection.
    pub selected: bool,
}

/// Export dialog state: the chosen format plus the file-name stem.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ExportChoice {
    /// Currently selected format.
    pub format: ExportFormat,
    /// User-supplied file-name stem, before sanitizing.
    pub stem: String,
}

impl ExportChoice {
    /// Creates a choice with the given format and stem.
    pub fn new(format: ExportFormat, stem: impl Into<String>) -> Self {
        Self {
            format,
            stem: stem.into(),
        }
    }

    /// Selects a format, returning whether the selection changed.
    pub fn select(&mut self, format: ExportFormat) -> bool {
        let changed = self.format != format;
        self.format = format;
        changed
    }

    /// Switches to the other format.
    pub fn toggle(&mut self) {
        self.format = self.format.toggled();
    }

    /// Whether CSV is currently selected.
    pub fn is_csv(&self) -> bool {
        self.format == ExportFormat::Csv
    }

    /// Option rows for rendering radio buttons, in display order.
    pub fn options(&self) -> Vec<ExportOption> {
        ExportFormat::ALL
            .iter()
            .map(|&format| ExportOption {
                format,
                label: format.label().to_string(),
                description: format.description().to_string(),
                extension_label: format!(".{}", format.extension()),
                selected: format == self.format,
            })
            .collect()
    }

    /// Sanitized stem actually used for the file name.
    pub fn sanitized_stem(&self) -> String {
        sanitize_stem(&self.stem)
    }

    /// Full suggested file name, for example `walk-forward-report.csv`.
    pub fn file_name(&self) -> String {
        format!("{}.{}", self.sanitized_stem(), self.format.extension())
    }

    /// MIME content type of the selected format.
    pub fn content_type(&self) -> &'static str {
        self.format.content_type()
    }

    /// Summary line for the dialog footer, for example
    /// `Exports walk-forward-report.csv (text/csv; charset=utf-8)`.
    pub fn summary_line(&self) -> String {
        format!("Exports {} ({})", self.file_name(), self.content_type())
    }
}

/// Sanitizes a user-supplied file-name stem.
///
/// Strips a trailing `.txt`/`.csv`, keeps ASCII letters, digits, `-`,
/// and `_`, collapses every other run of characters to one `-`, trims
/// leading/trailing separators, and caps the length. An empty result
/// falls back to [`DEFAULT_EXPORT_STEM`], so an export always has a name.
pub fn sanitize_stem(raw: &str) -> String {
    let trimmed = raw.trim();
    let without_extension = match trimmed.rsplit_once('.') {
        Some((stem, extension)) if ExportFormat::parse(extension).is_some() => stem,
        _ => trimmed,
    };
    let mut cleaned = String::new();
    let mut last_was_separator = true;
    for ch in without_extension.chars() {
        if ch.is_ascii_alphanumeric() || ch == '_' {
            cleaned.push(ch);
            last_was_separator = false;
        } else if !last_was_separator {
            cleaned.push('-');
            last_was_separator = true;
        }
        if cleaned.len() >= MAX_STEM_CHARS {
            break;
        }
    }
    let cleaned = cleaned.trim_matches(['-', '_']);
    if cleaned.is_empty() {
        DEFAULT_EXPORT_STEM.to_string()
    } else {
        cleaned.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_choice_is_text_with_default_name() {
        let choice = ExportChoice::default();
        assert_eq!(choice.format, ExportFormat::Text);
        assert!(!choice.is_csv());
        assert_eq!(choice.file_name(), "walk-forward-report.txt");
        assert_eq!(choice.content_type(), "text/plain; charset=utf-8");
        assert!(choice.summary_line().contains("walk-forward-report.txt"));
    }

    #[test]
    fn selecting_csv_updates_name_type_and_options() {
        let mut choice = ExportChoice::new(ExportFormat::Text, "btcusdt 15m wf");
        assert!(choice.select(ExportFormat::Csv));
        assert!(!choice.select(ExportFormat::Csv));
        assert!(choice.is_csv());
        assert_eq!(choice.file_name(), "btcusdt-15m-wf.csv");
        assert_eq!(choice.content_type(), "text/csv; charset=utf-8");
        let options = choice.options();
        assert_eq!(options.len(), 2);
        assert_eq!(options[0].label, "Plain text");
        assert_eq!(options[0].extension_label, ".txt");
        assert!(!options[0].selected);
        assert_eq!(options[1].label, "CSV");
        assert!(options[1].selected);
        assert!(!options[1].description.is_empty());
    }

    #[test]
    fn toggle_round_trips_between_formats() {
        let mut choice = ExportChoice::default();
        choice.toggle();
        assert_eq!(choice.format, ExportFormat::Csv);
        choice.toggle();
        assert_eq!(choice.format, ExportFormat::Text);
        assert_eq!(ExportFormat::Text.toggled().toggled(), ExportFormat::Text);
    }

    #[test]
    fn parse_accepts_names_and_extensions_case_insensitively() {
        assert_eq!(ExportFormat::parse("csv"), Some(ExportFormat::Csv));
        assert_eq!(ExportFormat::parse(" .CSV "), Some(ExportFormat::Csv));
        assert_eq!(ExportFormat::parse("txt"), Some(ExportFormat::Text));
        assert_eq!(ExportFormat::parse("Plain"), Some(ExportFormat::Text));
        assert_eq!(
            ExportFormat::parse("comma-separated"),
            Some(ExportFormat::Csv)
        );
        assert_eq!(ExportFormat::parse("pdf"), None);
        assert_eq!(ExportFormat::parse(""), None);
        assert_eq!(
            ExportFormat::from_file_name("report.csv"),
            Some(ExportFormat::Csv)
        );
        assert_eq!(
            ExportFormat::from_file_name("report.TXT"),
            Some(ExportFormat::Text)
        );
        assert_eq!(ExportFormat::from_file_name("report"), None);
        assert_eq!(ExportFormat::from_file_name("report.json"), None);
    }

    #[test]
    fn sanitize_stem_cleans_and_falls_back() {
        assert_eq!(sanitize_stem("  My Report! (final) "), "My-Report-final");
        assert_eq!(sanitize_stem("wf_report.csv"), "wf_report");
        assert_eq!(sanitize_stem("wf.txt"), "wf");
        assert_eq!(sanitize_stem("a/b\\c:d"), "a-b-c-d");
        assert_eq!(sanitize_stem(""), DEFAULT_EXPORT_STEM);
        assert_eq!(sanitize_stem("***"), DEFAULT_EXPORT_STEM);
        assert_eq!(sanitize_stem("--__--"), DEFAULT_EXPORT_STEM);
        let long = sanitize_stem(&"x".repeat(200));
        assert_eq!(long.chars().count(), MAX_STEM_CHARS);
    }

    #[test]
    fn disclaimer_travels_with_both_formats() {
        let text = ExportFormat::Text.disclaimer_line();
        assert_eq!(text, EXPORT_DISCLAIMER);
        assert!(text.contains("do not predict future returns"));
        let csv = ExportFormat::Csv.disclaimer_line();
        assert!(csv.starts_with("# "));
        assert!(csv.contains("not a profit claim"));
    }

    #[test]
    fn format_metadata_is_stable_and_distinct() {
        assert_eq!(ExportFormat::ALL.len(), 2);
        assert_eq!(ExportFormat::Text.as_str(), "text");
        assert_eq!(ExportFormat::Csv.as_str(), "csv");
        assert_ne!(
            ExportFormat::Text.extension(),
            ExportFormat::Csv.extension()
        );
        assert_ne!(
            ExportFormat::Text.content_type(),
            ExportFormat::Csv.content_type()
        );
        for format in ExportFormat::ALL {
            assert_eq!(ExportFormat::parse(format.as_str()), Some(format));
            assert_eq!(ExportFormat::parse(format.extension()), Some(format));
        }
    }
}
