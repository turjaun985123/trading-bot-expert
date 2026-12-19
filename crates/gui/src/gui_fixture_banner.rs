//! Fixture source banner model for the Trading Bot Expert GUI.
//!
//! The banner exists so fixture data can never be mistaken for live market
//! data. Synthetic candles are labelled synthetic, recorded candles are
//! labelled recorded (and therefore possibly stale), and an unknown source
//! is labelled unverified. No variant of this banner may honestly be
//! described as live, and none of them implies that any order was placed.
//!
//! This module is pure logic: it performs no network or file I/O, holds no
//! credentials, and makes no profit or accuracy claims.

/// Symbol used when a banner is built without one.
pub const DEFAULT_SYMBOL: &str = "BTCUSDT";

/// Timeframe used when a banner is built without one.
pub const DEFAULT_TIMEFRAME: &str = "15m";

/// Maximum number of characters kept from a free-form source note.
pub const MAX_SOURCE_NOTE_CHARS: usize = 160;

/// Maximum number of characters kept from a sanitised symbol.
pub const MAX_SYMBOL_CHARS: usize = 20;

/// Maximum number of characters kept from a sanitised timeframe.
pub const MAX_TIMEFRAME_CHARS: usize = 8;

/// Standing reminder appended to every honesty message.
pub const NO_ORDERS_NOTE: &str = "No orders are placed from fixture data.";

/// Where the candles behind a chart actually came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum FixtureSourceKind {
    /// Generated locally, shaped like testnet klines but invented.
    #[default]
    Synthetic,
    /// Captured earlier and replayed offline; possibly stale.
    Recorded,
    /// Provenance not established; treat every value as unverified.
    Unknown,
}

impl FixtureSourceKind {
    /// Short badge text suitable for a pill or tag in the GUI.
    pub fn badge_label(self) -> &'static str {
        match self {
            Self::Synthetic => "SYNTHETIC FIXTURE",
            Self::Recorded => "RECORDED FIXTURE",
            Self::Unknown => "UNKNOWN SOURCE",
        }
    }

    /// Plain-language name of the source kind.
    pub fn label(self) -> &'static str {
        match self {
            Self::Synthetic => "synthetic fixture",
            Self::Recorded => "recorded fixture",
            Self::Unknown => "unknown source",
        }
    }

    /// Whether the data was generated rather than observed.
    pub fn is_synthetic(self) -> bool {
        matches!(self, Self::Synthetic)
    }

    /// Whether the data was captured earlier and replayed.
    pub fn is_recorded(self) -> bool {
        matches!(self, Self::Recorded)
    }

    /// Whether the provenance of the data is not established.
    pub fn is_unknown(self) -> bool {
        matches!(self, Self::Unknown)
    }

    /// Visual emphasis the GUI should give this banner.
    pub fn tone(self) -> BannerTone {
        match self {
            Self::Synthetic => BannerTone::Warning,
            Self::Recorded => BannerTone::Caution,
            Self::Unknown => BannerTone::Warning,
        }
    }

    /// One-sentence honesty statement for this source kind.
    pub fn honesty_note(self) -> &'static str {
        match self {
            Self::Synthetic => concat!(
                "Synthetic fixture shaped like Binance Spot testnet klines. ",
                "It is not live market data and not recorded market history.",
            ),
            Self::Recorded => concat!(
                "Recorded fixture replayed offline. ",
                "It is not live market data and may be stale.",
            ),
            Self::Unknown => concat!(
                "Data source is unknown. ",
                "Treat every value as unverified until its provenance is established.",
            ),
        }
    }
}

/// Visual emphasis for a banner, independent of any concrete GUI toolkit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum BannerTone {
    /// Neutral informational emphasis.
    Info,
    /// Noticeable emphasis: the data is real but not current.
    Caution,
    /// Strong emphasis: the data is invented or unverified.
    #[default]
    Warning,
}

impl BannerTone {
    /// Plain-language name of the tone.
    pub fn label(self) -> &'static str {
        match self {
            Self::Info => "info",
            Self::Caution => "caution",
            Self::Warning => "warning",
        }
    }

    /// Whether this tone demands the strongest visual treatment.
    pub fn is_warning(self) -> bool {
        matches!(self, Self::Warning)
    }
}

/// A description someone might try to attach to the displayed data.
///
/// [`FixtureBanner::claim_is_honest`] decides which claims a banner can
/// support, so UI copy can be checked instead of trusted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BannerClaim {
    /// Claiming the data is live market data.
    Live,
    /// Claiming the data is recorded market history.
    Recorded,
    /// Claiming the data is synthetic.
    Synthetic,
    /// Claiming the data is merely shaped like testnet klines.
    TestnetShaped,
}

/// Sanitise a symbol for display: trimmed, upper-cased, restricted to
/// alphanumerics, `-` and `_`, and length-capped. Empty or malformed input
/// becomes `"UNKNOWN"` rather than panicking or rendering blank.
pub fn sanitize_symbol(raw: &str) -> String {
    let cleaned: String = raw
        .trim()
        .chars()
        .filter(|ch| ch.is_ascii_alphanumeric() || *ch == '-' || *ch == '_')
        .take(MAX_SYMBOL_CHARS)
        .collect::<String>()
        .to_ascii_uppercase();
    if cleaned.is_empty() {
        "UNKNOWN".to_string()
    } else {
        cleaned
    }
}

/// Sanitise a timeframe for display: trimmed, lower-cased, restricted to
/// alphanumerics, and length-capped. Empty or malformed input becomes
/// `"unknown"` rather than panicking or rendering blank.
pub fn sanitize_timeframe(raw: &str) -> String {
    let cleaned: String = raw
        .trim()
        .chars()
        .filter(|ch| ch.is_ascii_alphanumeric())
        .take(MAX_TIMEFRAME_CHARS)
        .collect::<String>()
        .to_ascii_lowercase();
    if cleaned.is_empty() {
        "unknown".to_string()
    } else {
        cleaned
    }
}

/// Sanitise a free-form source note: trimmed, flattened to one line, and
/// length-capped so a long note cannot break the banner layout.
pub fn sanitize_source_note(raw: &str) -> String {
    raw.trim()
        .chars()
        .map(|ch| if ch == '\n' || ch == '\r' { ' ' } else { ch })
        .take(MAX_SOURCE_NOTE_CHARS)
        .collect()
}

/// A fixture source banner: what the data is, for which symbol and
/// timeframe, and how many candles it covers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FixtureBanner {
    /// Provenance of the displayed candles.
    pub kind: FixtureSourceKind,
    /// Sanitised symbol, for example `BTCUSDT`.
    pub symbol: String,
    /// Sanitised timeframe, for example `15m`.
    pub timeframe: String,
    /// Number of candles the fixture contains.
    pub candle_count: usize,
    /// Optional extra provenance note, already sanitised.
    pub source_note: String,
}

impl Default for FixtureBanner {
    /// The Step 3 default view: a synthetic BTCUSDT 15m fixture with no
    /// candles loaded yet. Synthetic is the safe default because it makes
    /// the weakest claim about the data.
    fn default() -> Self {
        Self::new(
            FixtureSourceKind::Synthetic,
            DEFAULT_SYMBOL,
            DEFAULT_TIMEFRAME,
            0,
        )
    }
}

impl FixtureBanner {
    /// Build a banner, sanitising the symbol and timeframe for display.
    pub fn new(
        kind: FixtureSourceKind,
        symbol: &str,
        timeframe: &str,
        candle_count: usize,
    ) -> Self {
        Self {
            kind,
            symbol: sanitize_symbol(symbol),
            timeframe: sanitize_timeframe(timeframe),
            candle_count,
            source_note: String::new(),
        }
    }

    /// Banner for the Step 3 synthetic fixture: BTCUSDT on the 15m
    /// timeframe, generated locally and labelled as such.
    pub fn synthetic_btcusdt_15m(candle_count: usize) -> Self {
        Self::new(
            FixtureSourceKind::Synthetic,
            DEFAULT_SYMBOL,
            DEFAULT_TIMEFRAME,
            candle_count,
        )
    }

    /// Banner for a recorded fixture replayed offline.
    pub fn recorded(symbol: &str, timeframe: &str, candle_count: usize) -> Self {
        Self::new(FixtureSourceKind::Recorded, symbol, timeframe, candle_count)
    }

    /// Banner for data whose provenance has not been established.
    pub fn unknown(symbol: &str, timeframe: &str, candle_count: usize) -> Self {
        Self::new(FixtureSourceKind::Unknown, symbol, timeframe, candle_count)
    }

    /// Attach a short provenance note, sanitised to a single capped line.
    pub fn with_source_note(mut self, note: &str) -> Self {
        self.source_note = sanitize_source_note(note);
        self
    }

    /// Return a copy whose candle count grows by `added`, saturating at
    /// `usize::MAX` instead of overflowing.
    pub fn with_added_candles(mut self, added: usize) -> Self {
        self.candle_count = self.candle_count.saturating_add(added);
        self
    }

    /// Visual emphasis the GUI should give this banner.
    pub fn tone(&self) -> BannerTone {
        self.kind.tone()
    }

    /// Short badge text, for example `SYNTHETIC FIXTURE`.
    pub fn badge_label(&self) -> &'static str {
        self.kind.badge_label()
    }

    /// Whether synthetic or unverified data demands prominent placement
    /// rather than a footnote.
    pub fn requires_prominent_display(&self) -> bool {
        self.tone().is_warning()
    }

    /// Whether this banner's data may honestly be called live. Fixture
    /// data never may, whatever its kind.
    pub fn may_be_described_as_live(&self) -> bool {
        false
    }

    /// Whether this banner's data may honestly be called recorded history.
    pub fn may_be_described_as_recorded(&self) -> bool {
        self.kind.is_recorded()
    }

    /// Whether this banner's data may honestly be called synthetic.
    pub fn may_be_described_as_synthetic(&self) -> bool {
        self.kind.is_synthetic()
    }

    /// Decide whether a proposed description of the data is honest for
    /// this banner. Unknown provenance supports no claim at all.
    pub fn claim_is_honest(&self, claim: BannerClaim) -> bool {
        match claim {
            BannerClaim::Live => self.may_be_described_as_live(),
            BannerClaim::Recorded => self.may_be_described_as_recorded(),
            BannerClaim::Synthetic => self.may_be_described_as_synthetic(),
            BannerClaim::TestnetShaped => self.kind.is_synthetic(),
        }
    }

    /// Candle count with correct singular/plural wording.
    pub fn candle_count_label(&self) -> String {
        if self.candle_count == 1 {
            "1 candle".to_string()
        } else {
            format!("{} candles", self.candle_count)
        }
    }

    /// Headline naming the source kind, symbol, and timeframe.
    pub fn headline(&self) -> String {
        format!(
            "{} data - {} {}",
            self.kind.badge_label(),
            self.symbol,
            self.timeframe
        )
    }

    /// Full honesty statement: what the data is, what it is not, and the
    /// standing no-orders reminder.
    pub fn honesty_text(&self) -> String {
        format!("{} {NO_ORDERS_NOTE}", self.kind.honesty_note())
    }

    /// Compact detail line: symbol, timeframe, and candle count.
    pub fn detail_line(&self) -> String {
        format!(
            "{} | {} | {}",
            self.symbol,
            self.timeframe,
            self.candle_count_label()
        )
    }

    /// The banner as display lines: headline, honesty text, detail line,
    /// and the source note when one is present.
    pub fn lines(&self) -> Vec<String> {
        let mut lines = vec![self.headline(), self.honesty_text(), self.detail_line()];
        if !self.source_note.is_empty() {
            lines.push(self.source_note.clone());
        }
        lines
    }

    /// The banner as one multi-line string, for plain-text surfaces.
    pub fn render_text(&self) -> String {
        self.lines().join("\n")
    }

    /// Single-sentence label for screen readers and tooltips.
    pub fn accessibility_label(&self) -> String {
        format!(
            "{}, {}, {}: {}",
            self.kind.label(),
            self.symbol,
            self.timeframe,
            self.honesty_text(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn synthetic_banner_is_labelled_synthetic_and_not_live() {
        let banner = FixtureBanner::synthetic_btcusdt_15m(42);
        assert_eq!(banner.badge_label(), "SYNTHETIC FIXTURE");
        assert_eq!(banner.headline(), "SYNTHETIC FIXTURE data - BTCUSDT 15m");
        assert!(banner.honesty_text().contains("not live market data"));
        assert!(banner
            .honesty_text()
            .contains("not recorded market history"));
        assert!(banner.honesty_text().contains(NO_ORDERS_NOTE));
        assert!(!banner.may_be_described_as_live());
        assert!(!banner.may_be_described_as_recorded());
        assert!(banner.may_be_described_as_synthetic());
        assert!(banner.requires_prominent_display());
        assert_eq!(banner.tone(), BannerTone::Warning);
    }

    #[test]
    fn recorded_banner_warns_about_staleness_but_not_invention() {
        let banner = FixtureBanner::recorded("BTCUSDT", "15m", 96);
        assert_eq!(banner.badge_label(), "RECORDED FIXTURE");
        assert!(banner.honesty_text().contains("may be stale"));
        assert!(banner.honesty_text().contains("not live market data"));
        assert!(banner.may_be_described_as_recorded());
        assert!(!banner.may_be_described_as_synthetic());
        assert!(!banner.may_be_described_as_live());
        assert!(!banner.requires_prominent_display());
        assert_eq!(banner.tone(), BannerTone::Caution);
    }

    #[test]
    fn unknown_banner_supports_no_claim_at_all() {
        let banner = FixtureBanner::unknown("BTCUSDT", "15m", 3);
        assert_eq!(banner.badge_label(), "UNKNOWN SOURCE");
        assert!(banner.honesty_text().contains("unverified"));
        assert!(banner.requires_prominent_display());
        assert!(!banner.claim_is_honest(BannerClaim::Live));
        assert!(!banner.claim_is_honest(BannerClaim::Recorded));
        assert!(!banner.claim_is_honest(BannerClaim::Synthetic));
        assert!(!banner.claim_is_honest(BannerClaim::TestnetShaped));
    }

    #[test]
    fn claim_honesty_matches_each_source_kind() {
        let synthetic = FixtureBanner::synthetic_btcusdt_15m(1);
        assert!(synthetic.claim_is_honest(BannerClaim::Synthetic));
        assert!(synthetic.claim_is_honest(BannerClaim::TestnetShaped));
        assert!(!synthetic.claim_is_honest(BannerClaim::Recorded));
        assert!(!synthetic.claim_is_honest(BannerClaim::Live));

        let recorded = FixtureBanner::recorded("BTCUSDT", "15m", 1);
        assert!(recorded.claim_is_honest(BannerClaim::Recorded));
        assert!(!recorded.claim_is_honest(BannerClaim::TestnetShaped));
        assert!(!recorded.claim_is_honest(BannerClaim::Live));
    }

    #[test]
    fn malformed_symbol_and_timeframe_are_sanitised_not_blank() {
        let banner = FixtureBanner::new(FixtureSourceKind::Synthetic, "  ", "", 0);
        assert_eq!(banner.symbol, "UNKNOWN");
        assert_eq!(banner.timeframe, "unknown");
        assert_eq!(sanitize_symbol(" btc/usdt "), "BTCUSDT");
        assert_eq!(sanitize_symbol("eth-usdt_perp"), "ETH-USDT_PERP");
        assert_eq!(sanitize_timeframe("15 M"), "15m");
        assert_eq!(sanitize_timeframe("!!!"), "unknown");
    }

    #[test]
    fn candle_count_wording_and_saturating_growth() {
        assert_eq!(
            FixtureBanner::synthetic_btcusdt_15m(0).candle_count_label(),
            "0 candles"
        );
        assert_eq!(
            FixtureBanner::synthetic_btcusdt_15m(1).candle_count_label(),
            "1 candle"
        );
        assert_eq!(
            FixtureBanner::synthetic_btcusdt_15m(2).detail_line(),
            "BTCUSDT | 15m | 2 candles",
        );
        let grown = FixtureBanner::synthetic_btcusdt_15m(usize::MAX).with_added_candles(10);
        assert_eq!(grown.candle_count, usize::MAX);
    }

    #[test]
    fn source_note_is_flattened_capped_and_optional_in_lines() {
        let plain = FixtureBanner::synthetic_btcusdt_15m(5);
        assert_eq!(plain.lines().len(), 3);

        let noted = plain.with_source_note("generated\nlocally for CI");
        assert_eq!(noted.source_note, "generated locally for CI");
        assert_eq!(noted.lines().len(), 4);
        assert_eq!(noted.lines()[3], "generated locally for CI");
        assert!(noted.render_text().contains("generated locally for CI"));

        let long_note = "x".repeat(MAX_SOURCE_NOTE_CHARS + 50);
        let capped = FixtureBanner::synthetic_btcusdt_15m(5).with_source_note(&long_note);
        assert_eq!(capped.source_note.chars().count(), MAX_SOURCE_NOTE_CHARS);
    }

    #[test]
    fn default_banner_is_the_synthetic_step3_view() {
        let banner = FixtureBanner::default();
        assert_eq!(banner.kind, FixtureSourceKind::Synthetic);
        assert_eq!(banner.symbol, DEFAULT_SYMBOL);
        assert_eq!(banner.timeframe, DEFAULT_TIMEFRAME);
        assert_eq!(banner.candle_count, 0);
        assert!(banner
            .accessibility_label()
            .starts_with("synthetic fixture, BTCUSDT, 15m:"));
    }
}
