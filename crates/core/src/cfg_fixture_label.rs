//! Fixture source labels: synthetic versus recorded, with honesty text.
//!
//! Step 3 tests must run in CI without any live network, so they use a
//! fixture shaped like Binance Spot testnet klines for BTCUSDT on the 15m
//! timeframe. That fixture is synthetic: it was generated, not captured
//! from a market. This module makes that distinction impossible to lose.
//! Every fixture carries a [`FixtureSource`], each source has fixed honesty
//! text that must travel with it, and helpers here audit free text for
//! claims a fixture cannot support (for example, presenting synthetic data
//! as recorded, live, or proof of profit).
//!
//! The rules encoded here are deliberately conservative:
//!
//! - Synthetic and unlabelled data must be described as synthetic.
//! - Recorded data may only be described as recorded testnet data, never
//!   as live-market data, and only when its capture time is known.
//! - No fixture of any kind is evidence of trading performance, and no
//!   wording here promises accuracy or profit.
//!
//! Pure logic only: no network, no file I/O, no credentials.

use std::fmt;
use std::str::FromStr;

/// Machine-readable label for synthetic (generated) fixture data.
pub const SYNTHETIC_LABEL: &str = "synthetic";

/// Machine-readable label for recorded (captured) fixture data.
pub const RECORDED_LABEL: &str = "recorded";

/// Machine-readable label for fixture data of unknown provenance.
pub const UNKNOWN_LABEL: &str = "unknown";

/// Honesty text that must accompany synthetic fixture data.
pub const SYNTHETIC_HONESTY_TEXT: &str = concat!(
    "Synthetic fixture: generated test data shaped like Binance Spot ",
    "testnet klines; not recorded market data and not evidence of live ",
    "performance."
);

/// Honesty text that must accompany recorded fixture data.
pub const RECORDED_HONESTY_TEXT: &str = concat!(
    "Recorded fixture: captured from Binance Spot testnet at the stated ",
    "time; testnet data only, not live-market data and not evidence of ",
    "live performance."
);

/// Honesty text that must accompany fixture data of unknown provenance.
pub const UNKNOWN_HONESTY_TEXT: &str = concat!(
    "Unlabelled fixture: provenance unknown; treat as synthetic and do ",
    "not present as recorded data or as live-market data."
);

/// Phrases synthetic or unknown data may never claim (unless negated).
pub const SYNTHETIC_FORBIDDEN_CLAIMS: &[&str] = &[
    "recorded from",
    "captured from",
    "live market data",
    "real market data",
    "actual market data",
    "live trading results",
    "real trading results",
    "guaranteed profit",
    "guaranteed returns",
    "proven profitability",
];

/// Phrases even recorded testnet data may never claim (unless negated).
pub const RECORDED_FORBIDDEN_CLAIMS: &[&str] = &[
    "live market data",
    "real market data",
    "actual market data",
    "live trading results",
    "real trading results",
    "guaranteed profit",
    "guaranteed returns",
    "proven profitability",
];

/// Where a fixture's data actually came from.
///
/// The default is [`FixtureSource::Synthetic`]: when in doubt, data is
/// treated as generated until recording is proven.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum FixtureSource {
    /// Generated test data, possibly shaped like real testnet responses.
    #[default]
    Synthetic,
    /// Captured from Binance Spot testnet at a known time.
    Recorded,
    /// Provenance not established; must be treated as synthetic.
    Unknown,
}

impl FixtureSource {
    /// Stable machine-readable label: `synthetic`, `recorded`, or `unknown`.
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Synthetic => SYNTHETIC_LABEL,
            Self::Recorded => RECORDED_LABEL,
            Self::Unknown => UNKNOWN_LABEL,
        }
    }

    /// Short badge suitable for log lines and report headings.
    pub fn badge(&self) -> &'static str {
        match self {
            Self::Synthetic => "[SYNTHETIC]",
            Self::Recorded => "[RECORDED-TESTNET]",
            Self::Unknown => "[UNLABELLED]",
        }
    }

    /// The fixed honesty text that must accompany data from this source.
    pub fn honesty_text(&self) -> &'static str {
        match self {
            Self::Synthetic => SYNTHETIC_HONESTY_TEXT,
            Self::Recorded => RECORDED_HONESTY_TEXT,
            Self::Unknown => UNKNOWN_HONESTY_TEXT,
        }
    }

    /// A distinctive fragment of the honesty text, used by the audit.
    pub fn honesty_marker(&self) -> &'static str {
        match self {
            Self::Synthetic => "not recorded market data",
            Self::Recorded => "testnet data only",
            Self::Unknown => "provenance unknown",
        }
    }

    /// True only for data known to be generated.
    pub fn is_synthetic(&self) -> bool {
        matches!(self, Self::Synthetic)
    }

    /// True only for data proven to be captured from testnet.
    pub fn is_recorded(&self) -> bool {
        matches!(self, Self::Recorded)
    }

    /// True when provenance has not been established.
    pub fn is_unknown(&self) -> bool {
        matches!(self, Self::Unknown)
    }

    /// True when the synthetic disclaimer must be shown with this data.
    ///
    /// Unknown provenance counts: unlabelled data gets the synthetic
    /// treatment until recording is proven.
    pub fn requires_synthetic_disclaimer(&self) -> bool {
        matches!(self, Self::Synthetic | Self::Unknown)
    }

    /// Whether this source may ever be described as live-market data.
    ///
    /// Always false: even recorded data here is testnet data.
    pub fn may_be_described_as_live(&self) -> bool {
        false
    }

    /// Whether results from this source may be presented as performance
    /// evidence. Always false, for every fixture source.
    pub fn may_be_presented_as_performance_evidence(&self) -> bool {
        false
    }

    /// Phrases this source may not claim in accompanying text.
    pub fn forbidden_claims(&self) -> &'static [&'static str] {
        match self {
            Self::Synthetic | Self::Unknown => SYNTHETIC_FORBIDDEN_CLAIMS,
            Self::Recorded => RECORDED_FORBIDDEN_CLAIMS,
        }
    }

    /// Parse a label or common alias, ignoring case and surrounding space.
    ///
    /// Returns `None` for empty or unrecognised input rather than guessing.
    pub fn parse_label(text: &str) -> Option<Self> {
        match text.trim().to_ascii_lowercase().as_str() {
            "synthetic" | "generated" | "mock" | "fake" | "simulated" => Some(Self::Synthetic),
            "recorded" | "captured" | "recorded-testnet" | "testnet-recorded" => {
                Some(Self::Recorded)
            }
            "unknown" | "unlabelled" | "unlabeled" | "unproven" => Some(Self::Unknown),
            _ => None,
        }
    }
}

impl fmt::Display for FixtureSource {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for FixtureSource {
    type Err = FixtureLabelError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        if text.trim().is_empty() {
            return Err(FixtureLabelError::EmptyLabel);
        }
        Self::parse_label(text).ok_or(FixtureLabelError::UnrecognizedLabel)
    }
}

/// Why a fixture label is not fit to publish alongside its data.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FixtureLabelError {
    /// The label text was empty or only whitespace.
    EmptyLabel,
    /// The label text named no known fixture source.
    UnrecognizedLabel,
    /// The symbol was empty or contained non-alphanumeric characters.
    InvalidSymbol,
    /// The timeframe was empty or contained non-alphanumeric characters.
    InvalidTimeframe,
    /// Recorded data was labelled without a known capture time.
    MissingCaptureTime,
    /// The free-text note claims more than the source can support.
    MisleadingNote,
}

impl fmt::Display for FixtureLabelError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let message = match self {
            Self::EmptyLabel => "fixture label is empty",
            Self::UnrecognizedLabel => "fixture label names no known source",
            Self::InvalidSymbol => "fixture symbol is empty or not alphanumeric",
            Self::InvalidTimeframe => "fixture timeframe is empty or not alphanumeric",
            Self::MissingCaptureTime => "recorded fixture has no capture time",
            Self::MisleadingNote => "fixture note claims more than the source supports",
        };
        f.write_str(message)
    }
}

impl std::error::Error for FixtureLabelError {}

/// A complete label for one fixture: source, market, and provenance.
///
/// `provenance_timestamp_ms` is the capture time for recorded data (and
/// optionally the generation time for synthetic data), in milliseconds
/// since the Unix epoch. Recorded labels are invalid without it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct FixtureLabel {
    /// Where the data came from.
    pub source: FixtureSource,
    /// Market symbol, normalised to upper case (for example `BTCUSDT`).
    pub symbol: String,
    /// Candle timeframe, normalised to lower case (for example `15m`).
    pub timeframe: String,
    /// Capture (or generation) time in epoch milliseconds, if known.
    pub provenance_timestamp_ms: Option<u64>,
    /// Optional free-text note; audited against the source on validation.
    pub note: String,
}

impl FixtureLabel {
    /// Build a label, normalising symbol case, timeframe case, and space.
    pub fn new(source: FixtureSource, symbol: &str, timeframe: &str) -> Self {
        Self {
            source,
            symbol: symbol.trim().to_ascii_uppercase(),
            timeframe: timeframe.trim().to_ascii_lowercase(),
            provenance_timestamp_ms: None,
            note: String::new(),
        }
    }

    /// The Step 3 fixture label: synthetic BTCUSDT 15m testnet-shaped data.
    pub fn synthetic_btcusdt_15m() -> Self {
        Self::new(FixtureSource::Synthetic, "BTCUSDT", "15m")
    }

    /// A recorded label with its capture time in epoch milliseconds.
    pub fn recorded(symbol: &str, timeframe: &str, captured_at_ms: u64) -> Self {
        let mut label = Self::new(FixtureSource::Recorded, symbol, timeframe);
        label.provenance_timestamp_ms = Some(captured_at_ms);
        label
    }

    /// Attach a free-text note, returning the updated label.
    pub fn with_note(mut self, note: &str) -> Self {
        self.note = note.trim().to_string();
        self
    }

    /// Attach a provenance timestamp, returning the updated label.
    pub fn with_provenance_timestamp_ms(mut self, timestamp_ms: u64) -> Self {
        self.provenance_timestamp_ms = Some(timestamp_ms);
        self
    }

    /// Symbol for display, never empty.
    pub fn display_symbol(&self) -> &str {
        if self.symbol.is_empty() {
            "unspecified symbol"
        } else {
            &self.symbol
        }
    }

    /// Timeframe for display, never empty.
    pub fn display_timeframe(&self) -> &str {
        if self.timeframe.is_empty() {
            "unspecified timeframe"
        } else {
            &self.timeframe
        }
    }

    /// The honesty text for this label's source.
    pub fn honesty_text(&self) -> &'static str {
        self.source.honesty_text()
    }

    /// One-line banner for logs and reports, honesty text included.
    pub fn banner(&self) -> String {
        let badge = self.source.badge();
        let symbol = self.display_symbol();
        let timeframe = self.display_timeframe();
        let honesty = self.honesty_text();
        format!("{badge} {symbol} {timeframe} fixture. {honesty}")
    }

    /// Machine-readable header line that can head a fixture file.
    ///
    /// The note is deliberately excluded: it is free text and could break
    /// the `key: value;` framing. Parse back with [`Self::parse_header_line`].
    pub fn header_line(&self) -> String {
        let source = self.source.as_str();
        let symbol = self.display_symbol();
        let timeframe = self.display_timeframe();
        let timestamp = match self.provenance_timestamp_ms {
            Some(value) => value.to_string(),
            None => "none".to_string(),
        };
        format!(
            "# fixture-source: {source}; symbol: {symbol}; timeframe: {timeframe}; \
             provenance-timestamp-ms: {timestamp}"
        )
    }

    /// Parse a header line produced by [`Self::header_line`].
    ///
    /// Tolerant of a leading `#`, extra spaces, and unknown keys; returns
    /// `None` when no recognisable `fixture-source` entry is present.
    /// Never panics on malformed input.
    pub fn parse_header_line(text: &str) -> Option<Self> {
        let body = text.trim().trim_start_matches('#').trim();
        let mut source: Option<FixtureSource> = None;
        let mut symbol = String::new();
        let mut timeframe = String::new();
        let mut timestamp_ms: Option<u64> = None;
        for entry in body.split(';') {
            let Some((key, value)) = entry.split_once(':') else {
                continue;
            };
            let key = key.trim().to_ascii_lowercase();
            let value = value.trim();
            match key.as_str() {
                "fixture-source" | "source" => source = FixtureSource::parse_label(value),
                "symbol" => symbol = value.to_ascii_uppercase(),
                "timeframe" => timeframe = value.to_ascii_lowercase(),
                "provenance-timestamp-ms" => {
                    timestamp_ms = value.parse::<u64>().ok().filter(|value| *value > 0);
                }
                _ => {}
            }
        }
        let mut label = Self::new(source?, &symbol, &timeframe);
        label.provenance_timestamp_ms = timestamp_ms;
        Some(label)
    }

    /// Check the label is fit to publish alongside its fixture.
    pub fn validate(&self) -> Result<(), FixtureLabelError> {
        if self.symbol.is_empty() || !self.symbol.chars().all(|c| c.is_ascii_alphanumeric()) {
            return Err(FixtureLabelError::InvalidSymbol);
        }
        let timeframe_ok =
            !self.timeframe.is_empty() && self.timeframe.chars().all(|c| c.is_ascii_alphanumeric());
        if !timeframe_ok {
            return Err(FixtureLabelError::InvalidTimeframe);
        }
        let capture_known = self.provenance_timestamp_ms.is_some_and(|value| value > 0);
        if self.source.is_recorded() && !capture_known {
            return Err(FixtureLabelError::MissingCaptureTime);
        }
        if contains_misleading_claim(&self.note, self.source) {
            return Err(FixtureLabelError::MisleadingNote);
        }
        Ok(())
    }

    /// True when [`Self::validate`] passes.
    pub fn is_valid(&self) -> bool {
        self.validate().is_ok()
    }
}

impl fmt::Display for FixtureLabel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.banner())
    }
}

/// One way accompanying text fails the honesty audit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HonestyIssue {
    /// The text was empty or only whitespace.
    EmptyText,
    /// The text never names the fixture source.
    MissingSourceLabel,
    /// The text lacks the source's honesty marker.
    MissingHonestyText,
    /// The text makes a claim this source cannot support.
    MisleadingClaim(&'static str),
}

impl fmt::Display for HonestyIssue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyText => f.write_str("accompanying text is empty"),
            Self::MissingSourceLabel => f.write_str("fixture source is not named"),
            Self::MissingHonestyText => f.write_str("honesty text is missing"),
            Self::MisleadingClaim(phrase) => {
                write!(f, "unsupported claim for this fixture source: {phrase:?}")
            }
        }
    }
}

/// Result of auditing text that accompanies a fixture.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct HonestyReport {
    /// The source the text was audited against.
    pub source: FixtureSource,
    /// Every problem found, in audit order; empty means honest.
    pub issues: Vec<HonestyIssue>,
}

impl HonestyReport {
    /// True when no issue was found.
    pub fn is_honest(&self) -> bool {
        self.issues.is_empty()
    }

    /// Number of issues found.
    pub fn len(&self) -> usize {
        self.issues.len()
    }

    /// True when no issue was found (pair for [`Self::len`]).
    pub fn is_empty(&self) -> bool {
        self.issues.is_empty()
    }

    /// One-line human summary of the audit outcome.
    pub fn summary(&self) -> String {
        if self.is_honest() {
            let source = self.source.as_str();
            return format!("{source} fixture text is honest");
        }
        let details: Vec<String> = self.issues.iter().map(ToString::to_string).collect();
        let joined = details.join("; ");
        format!("fixture text is not honest: {joined}")
    }
}

/// True when `phrase` occurs in `lower_text` without a nearby negation.
///
/// Both inputs must already be lower case. A preceding `not`, `never`, or
/// `no` within a short window makes the occurrence an honest disclaimer
/// ("not recorded market data") rather than a misleading claim.
pub fn contains_unnegated_phrase(lower_text: &str, phrase: &str) -> bool {
    if phrase.is_empty() {
        return false;
    }
    for (index, _) in lower_text.match_indices(phrase) {
        let prefix = &lower_text[..index];
        let window: String = prefix
            .chars()
            .rev()
            .take(16)
            .collect::<String>()
            .chars()
            .rev()
            .collect();
        let negated = window.contains("not ")
            || window.contains("never ")
            || window.contains("no ")
            || window.trim_end().ends_with("not");
        if !negated {
            return true;
        }
    }
    false
}

/// Every forbidden claim `text` makes for `source`, in list order.
pub fn misleading_claims(text: &str, source: FixtureSource) -> Vec<&'static str> {
    let lower = text.to_ascii_lowercase();
    source
        .forbidden_claims()
        .iter()
        .copied()
        .filter(|phrase| contains_unnegated_phrase(&lower, phrase))
        .collect()
}

/// True when `text` claims more than `source` can support.
pub fn contains_misleading_claim(text: &str, source: FixtureSource) -> bool {
    !misleading_claims(text, source).is_empty()
}

/// Classify fixture text by its own labelling, conservatively.
///
/// Synthetic markers win over recorded markers, so a disclaimer such as
/// "synthetic, not recorded" classifies as synthetic. Text with no marker
/// is [`FixtureSource::Unknown`], never assumed recorded.
pub fn classify_fixture_text(text: &str) -> FixtureSource {
    let lower = text.to_ascii_lowercase();
    let synthetic_markers = [
        "fixture-source: synthetic",
        "synthetic fixture",
        "generated test data",
        "generated fixture",
        "[synthetic]",
    ];
    if synthetic_markers
        .iter()
        .any(|marker| lower.contains(marker))
    {
        return FixtureSource::Synthetic;
    }
    let recorded_markers = [
        "fixture-source: recorded",
        "recorded fixture",
        "captured from binance spot testnet",
        "[recorded-testnet]",
    ];
    if recorded_markers.iter().any(|marker| lower.contains(marker)) {
        return FixtureSource::Recorded;
    }
    if lower.contains("unlabelled fixture") || lower.contains("provenance unknown") {
        return FixtureSource::Unknown;
    }
    FixtureSource::Unknown
}

/// Append the source's honesty text unless it is already present.
///
/// Empty input yields just the honesty text, so the result is always safe
/// to publish next to the fixture.
pub fn ensure_honesty_text(text: &str, source: FixtureSource) -> String {
    let trimmed = text.trim();
    let honesty = source.honesty_text();
    if trimmed.is_empty() {
        return honesty.to_string();
    }
    if trimmed
        .to_ascii_lowercase()
        .contains(source.honesty_marker())
    {
        return trimmed.to_string();
    }
    format!("{trimmed}\n{honesty}")
}

/// Audit text accompanying a fixture of the given source.
///
/// Honest text names the source, carries its honesty marker, and makes no
/// claim the source cannot support.
pub fn audit_fixture_text(text: &str, source: FixtureSource) -> HonestyReport {
    let mut issues = Vec::new();
    let lower = text.to_ascii_lowercase();
    if text.trim().is_empty() {
        issues.push(HonestyIssue::EmptyText);
    }
    let badge = source.badge().to_ascii_lowercase();
    let names_source = lower.contains(source.as_str())
        || lower.contains(badge.as_str())
        || (source.is_unknown() && lower.contains("unlabelled"));
    if !names_source {
        issues.push(HonestyIssue::MissingSourceLabel);
    }
    if !lower.contains(source.honesty_marker()) {
        issues.push(HonestyIssue::MissingHonestyText);
    }
    for phrase in misleading_claims(text, source) {
        issues.push(HonestyIssue::MisleadingClaim(phrase));
    }
    HonestyReport { source, issues }
}

/// Downgrade an unproven recorded claim to unknown provenance.
///
/// Recorded status needs both a capture timestamp and a source note;
/// without either, the honest label is [`FixtureSource::Unknown`].
/// Synthetic and unknown claims pass through unchanged.
pub fn downgrade_if_unproven(
    claimed: FixtureSource,
    has_capture_timestamp: bool,
    has_source_note: bool,
) -> FixtureSource {
    if claimed.is_recorded() && !(has_capture_timestamp && has_source_note) {
        FixtureSource::Unknown
    } else {
        claimed
    }
}

/// Conservative source for a fixture merged from two fixtures.
///
/// Any synthetic input makes the merge synthetic; recorded survives only
/// when both inputs are recorded; anything else is unknown.
pub fn merge_sources(first: FixtureSource, second: FixtureSource) -> FixtureSource {
    if first.is_synthetic() || second.is_synthetic() {
        FixtureSource::Synthetic
    } else if first.is_recorded() && second.is_recorded() {
        FixtureSource::Recorded
    } else {
        FixtureSource::Unknown
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn step3_fixture_is_synthetic_btcusdt_15m_and_valid() {
        let label = FixtureLabel::synthetic_btcusdt_15m();
        assert_eq!(label.source, FixtureSource::Synthetic);
        assert_eq!(label.symbol, "BTCUSDT");
        assert_eq!(label.timeframe, "15m");
        assert!(label.is_valid());
        assert!(label.source.requires_synthetic_disclaimer());
        assert!(!label.source.may_be_described_as_live());
        assert!(!label.source.may_be_presented_as_performance_evidence());
    }

    #[test]
    fn honesty_texts_are_distinct_and_never_promise_profit() {
        let texts = [
            FixtureSource::Synthetic.honesty_text(),
            FixtureSource::Recorded.honesty_text(),
            FixtureSource::Unknown.honesty_text(),
        ];
        assert_ne!(texts[0], texts[1]);
        assert_ne!(texts[1], texts[2]);
        for text in texts {
            let lower = text.to_ascii_lowercase();
            assert!(!lower.contains("guaranteed"));
            assert!(!lower.contains("profit"));
        }
        assert!(texts[0].contains("not recorded market data"));
        assert!(texts[1].contains("testnet data only"));
    }

    #[test]
    fn parse_label_accepts_aliases_and_rejects_garbage() {
        assert_eq!(
            FixtureSource::parse_label("  Synthetic "),
            Some(FixtureSource::Synthetic)
        );
        assert_eq!(
            FixtureSource::parse_label("CAPTURED"),
            Some(FixtureSource::Recorded)
        );
        assert_eq!(
            FixtureSource::parse_label("unlabelled"),
            Some(FixtureSource::Unknown)
        );
        assert_eq!(FixtureSource::parse_label(""), None);
        assert_eq!(FixtureSource::parse_label("live"), None);
        assert_eq!(
            "recorded".parse::<FixtureSource>(),
            Ok(FixtureSource::Recorded)
        );
        assert_eq!(
            "".parse::<FixtureSource>(),
            Err(FixtureLabelError::EmptyLabel)
        );
    }

    #[test]
    fn recorded_label_requires_capture_time() {
        let missing = FixtureLabel::new(FixtureSource::Recorded, "BTCUSDT", "15m");
        assert_eq!(
            missing.validate(),
            Err(FixtureLabelError::MissingCaptureTime)
        );
        let zero = FixtureLabel::recorded("BTCUSDT", "15m", 0);
        assert_eq!(zero.validate(), Err(FixtureLabelError::MissingCaptureTime));
        let proven = FixtureLabel::recorded("btcusdt", "15M", 1_700_000_000_000);
        assert!(proven.is_valid());
        assert_eq!(proven.symbol, "BTCUSDT");
        assert_eq!(proven.timeframe, "15m");
    }

    #[test]
    fn header_line_round_trips_and_malformed_input_is_safe() {
        let label = FixtureLabel::recorded("BTCUSDT", "15m", 1_700_000_000_000);
        let parsed = FixtureLabel::parse_header_line(&label.header_line());
        assert_eq!(parsed, Some(label));
        let synthetic = FixtureLabel::synthetic_btcusdt_15m();
        assert_eq!(
            FixtureLabel::parse_header_line(&synthetic.header_line()),
            Some(synthetic)
        );
        assert_eq!(FixtureLabel::parse_header_line(""), None);
        assert_eq!(FixtureLabel::parse_header_line(";;;:::"), None);
        assert_eq!(
            FixtureLabel::parse_header_line("# fixture-source: bogus"),
            None
        );
    }

    #[test]
    fn misleading_claims_flagged_but_negations_pass() {
        let claim = "Recorded from the exchange: live market data, guaranteed profit.";
        assert!(contains_misleading_claim(claim, FixtureSource::Synthetic));
        assert!(contains_misleading_claim(claim, FixtureSource::Recorded));
        let honest = FixtureSource::Synthetic.honesty_text();
        assert!(!contains_misleading_claim(honest, FixtureSource::Synthetic));
        let recorded_honest = FixtureSource::Recorded.honesty_text();
        assert!(!contains_misleading_claim(
            recorded_honest,
            FixtureSource::Recorded
        ));
        let unknown_honest = FixtureSource::Unknown.honesty_text();
        assert!(!contains_misleading_claim(
            unknown_honest,
            FixtureSource::Unknown
        ));
        assert!(audit_fixture_text(unknown_honest, FixtureSource::Unknown).is_honest());
        let note =
            FixtureLabel::synthetic_btcusdt_15m().with_note("captured from testnet yesterday");
        assert_eq!(note.validate(), Err(FixtureLabelError::MisleadingNote));
    }

    #[test]
    fn audit_requires_label_and_honesty_text() {
        let bare = audit_fixture_text("BTCUSDT candles", FixtureSource::Synthetic);
        assert!(!bare.is_honest());
        assert!(bare.issues.contains(&HonestyIssue::MissingSourceLabel));
        assert!(bare.issues.contains(&HonestyIssue::MissingHonestyText));
        assert_eq!(bare.len(), bare.issues.len());
        assert!(!bare.is_empty());

        let fixed = ensure_honesty_text("BTCUSDT candles", FixtureSource::Synthetic);
        let report = audit_fixture_text(&fixed, FixtureSource::Synthetic);
        assert!(report.is_honest(), "{}", report.summary());
        assert!(report.is_empty());

        let empty = audit_fixture_text("   ", FixtureSource::Unknown);
        assert!(empty.issues.contains(&HonestyIssue::EmptyText));
        assert_eq!(
            ensure_honesty_text("", FixtureSource::Unknown),
            UNKNOWN_HONESTY_TEXT
        );
    }

    #[test]
    fn ensure_honesty_text_does_not_duplicate() {
        let once = ensure_honesty_text("data", FixtureSource::Recorded);
        let twice = ensure_honesty_text(&once, FixtureSource::Recorded);
        assert_eq!(once, twice);
        assert!(audit_fixture_text(&once, FixtureSource::Recorded).is_honest());
    }

    #[test]
    fn classify_is_conservative() {
        assert_eq!(
            classify_fixture_text("Synthetic fixture, not recorded market data"),
            FixtureSource::Synthetic
        );
        assert_eq!(
            classify_fixture_text(RECORDED_HONESTY_TEXT),
            FixtureSource::Recorded
        );
        assert_eq!(classify_fixture_text(""), FixtureSource::Unknown);
        assert_eq!(
            classify_fixture_text("some candles with no label"),
            FixtureSource::Unknown
        );
        assert_eq!(
            classify_fixture_text(&FixtureLabel::synthetic_btcusdt_15m().header_line()),
            FixtureSource::Synthetic
        );
    }

    #[test]
    fn downgrade_and_merge_never_upgrade_provenance() {
        assert_eq!(
            downgrade_if_unproven(FixtureSource::Recorded, true, false),
            FixtureSource::Unknown
        );
        assert_eq!(
            downgrade_if_unproven(FixtureSource::Recorded, false, true),
            FixtureSource::Unknown
        );
        assert_eq!(
            downgrade_if_unproven(FixtureSource::Recorded, true, true),
            FixtureSource::Recorded
        );
        assert_eq!(
            downgrade_if_unproven(FixtureSource::Synthetic, false, false),
            FixtureSource::Synthetic
        );
        assert_eq!(
            merge_sources(FixtureSource::Recorded, FixtureSource::Synthetic),
            FixtureSource::Synthetic
        );
        assert_eq!(
            merge_sources(FixtureSource::Recorded, FixtureSource::Unknown),
            FixtureSource::Unknown
        );
        assert_eq!(
            merge_sources(FixtureSource::Recorded, FixtureSource::Recorded),
            FixtureSource::Recorded
        );
    }

    #[test]
    fn banner_names_source_market_and_disclaimer() {
        let banner = FixtureLabel::synthetic_btcusdt_15m().banner();
        assert!(banner.starts_with("[SYNTHETIC] BTCUSDT 15m"));
        assert!(banner.contains("not recorded market data"));
        let blank = FixtureLabel::default().banner();
        assert!(blank.contains("unspecified symbol"));
        assert_eq!(
            FixtureLabel::new(FixtureSource::Synthetic, "BTC USDT", "15m").validate(),
            Err(FixtureLabelError::InvalidSymbol)
        );
    }
}
