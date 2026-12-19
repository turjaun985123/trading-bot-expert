//! Live-disabled banner model for the Trading Bot Expert GUI.
//!
//! Step 3 is deliberately incapable of live trading: it targets the
//! Binance Spot testnet only, needs no API keys, and places no orders.
//! This module is the pure, presentation-agnostic model behind the
//! banner that says so. It decides the banner's severity, headline,
//! body text, stable machine-readable code, and whether the user may
//! dismiss it, given a small description of the current environment.
//!
//! The module performs no network or file I/O, holds no credentials,
//! and contains no endpoint addresses. Rendering (colours, layout,
//! widgets) belongs to the GUI layer; this file only supplies text,
//! severity, and semantic tokens the renderer can map to a theme.
//!
//! Safety posture, in descending order of severity:
//!
//! * A live environment or an explicit live request is refused and
//!   reported as [`BannerSeverity::Critical`], non-dismissible.
//! * An orders-enabled flag in this build is likewise critical,
//!   because Step 3 must never place orders.
//! * Unexpected API keys and unknown environments are warnings.
//! * Synthetic fixture data is a warning so it is never mistaken for
//!   real market data.
//! * The normal testnet / paper state is an informational banner
//!   stating that live trading is disabled; it may be dismissed.

/// Default symbol shown when the caller supplies an empty label.
pub const DEFAULT_SYMBOL: &str = "BTCUSDT";

/// Default timeframe shown when the caller supplies an empty label.
pub const DEFAULT_TIMEFRAME: &str = "15m";

/// Maximum number of characters kept from a caller-supplied label.
pub const MAX_LABEL_CHARS: usize = 32;

/// Stable code for the refused-live banner.
pub const CODE_LIVE_REFUSED: &str = "live-refused";

/// Stable code for the orders-disabled banner.
pub const CODE_ORDERS_DISABLED: &str = "orders-disabled";

/// Stable code for the unexpected-API-keys banner.
pub const CODE_KEYS_UNEXPECTED: &str = "api-keys-unexpected";

/// Stable code for the unknown-environment banner.
pub const CODE_ENVIRONMENT_UNKNOWN: &str = "environment-unknown";

/// Stable code for the synthetic-fixture banner.
pub const CODE_FIXTURE_DATA: &str = "fixture-data";

/// Stable code for the normal live-disabled informational banner.
pub const CODE_LIVE_DISABLED: &str = "live-disabled";

/// How strongly the banner should demand the user's attention.
///
/// Variants are declared in ascending order, so the derived ordering
/// ranks `Info` below `Warning` below `Critical`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub enum BannerSeverity {
    /// Normal, expected state; informational only.
    #[default]
    Info,
    /// Something deserves attention but work may continue.
    Warning,
    /// A refused or unsafe configuration; work must not proceed
    /// as if the configuration were acceptable.
    Critical,
}

impl BannerSeverity {
    /// Short human-readable label, e.g. for a badge next to the text.
    pub fn label(self) -> &'static str {
        match self {
            Self::Info => "Info",
            Self::Warning => "Warning",
            Self::Critical => "Critical",
        }
    }

    /// Semantic theme token the renderer maps to a colour. Keeping
    /// this a token (not a colour value) keeps the model theme-free.
    pub fn theme_token(self) -> &'static str {
        match self {
            Self::Info => "banner.info",
            Self::Warning => "banner.warning",
            Self::Critical => "banner.critical",
        }
    }

    /// Numeric rank for sorting; higher is more severe.
    pub fn rank(self) -> u8 {
        match self {
            Self::Info => 0,
            Self::Warning => 1,
            Self::Critical => 2,
        }
    }

    /// Whether this severity blocks proceeding as configured.
    pub fn is_blocking(self) -> bool {
        matches!(self, Self::Critical)
    }

    /// The more severe of two severities.
    pub fn max_of(self, other: Self) -> Self {
        if other > self {
            other
        } else {
            self
        }
    }
}

/// The environment the GUI believes it is connected to (or not).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum TradingEnvironment {
    /// Binance Spot testnet: the only networked environment allowed.
    #[default]
    Testnet,
    /// Offline synthetic fixture data, shaped like testnet data.
    Fixture,
    /// Local paper / simulated trading with no venue connection.
    Paper,
    /// A live venue. Always refused in this build.
    Live,
    /// The environment could not be determined.
    Unknown,
}

impl TradingEnvironment {
    /// Short human-readable label for the environment.
    pub fn label(self) -> &'static str {
        match self {
            Self::Testnet => "Testnet",
            Self::Fixture => "Fixture",
            Self::Paper => "Paper",
            Self::Live => "Live",
            Self::Unknown => "Unknown",
        }
    }

    /// Whether this environment is permitted in this build.
    pub fn is_permitted(self) -> bool {
        matches!(self, Self::Testnet | Self::Fixture | Self::Paper)
    }
}

/// One concrete reason a banner is being shown.
///
/// A context can raise several reasons at once; the banner surfaces
/// the most severe one as its headline and mentions the rest in its
/// body, so no safety-relevant fact is hidden behind another.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BannerReason {
    /// Live trading was requested or a live environment was selected.
    LiveRefused,
    /// An orders-enabled flag is set in a build that must not order.
    OrdersEnabled,
    /// API keys are present even though none are needed or wanted.
    ApiKeysPresent,
    /// The environment could not be determined.
    EnvironmentUnknown,
    /// The data on screen is a synthetic fixture, not market data.
    FixtureData,
    /// Normal state: live trading is disabled by design.
    LiveDisabledByDesign,
}

impl BannerReason {
    /// Severity this reason contributes on its own.
    pub fn severity(self) -> BannerSeverity {
        match self {
            Self::LiveRefused | Self::OrdersEnabled => BannerSeverity::Critical,
            Self::ApiKeysPresent | Self::EnvironmentUnknown | Self::FixtureData => {
                BannerSeverity::Warning
            }
            Self::LiveDisabledByDesign => BannerSeverity::Info,
        }
    }

    /// Stable machine-readable code for logs and tests.
    pub fn code(self) -> &'static str {
        match self {
            Self::LiveRefused => CODE_LIVE_REFUSED,
            Self::OrdersEnabled => CODE_ORDERS_DISABLED,
            Self::ApiKeysPresent => CODE_KEYS_UNEXPECTED,
            Self::EnvironmentUnknown => CODE_ENVIRONMENT_UNKNOWN,
            Self::FixtureData => CODE_FIXTURE_DATA,
            Self::LiveDisabledByDesign => CODE_LIVE_DISABLED,
        }
    }

    /// Whether a banner whose primary reason is this may be dismissed.
    ///
    /// Refusals and unexpected credentials stay on screen until the
    /// underlying condition changes; informational and fixture
    /// notices may be acknowledged and hidden for the session.
    pub fn is_dismissible(self) -> bool {
        matches!(
            self,
            Self::FixtureData | Self::LiveDisabledByDesign | Self::EnvironmentUnknown
        )
    }
}

/// Inputs the banner decision is made from.
///
/// All fields are plain values supplied by the caller; constructing a
/// context never reads configuration, files, or the network. Labels
/// are sanitised when the banner is built, so arbitrary user text is
/// safe to pass here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BannerContext {
    /// Environment the GUI believes it is in.
    pub environment: TradingEnvironment,
    /// Whether the user (or a config value) asked for live trading.
    pub live_requested: bool,
    /// Whether some flag claims order placement is enabled.
    pub orders_enabled: bool,
    /// Whether API keys are present in the environment. The keys
    /// themselves are never passed to this module, only this flag.
    pub api_keys_present: bool,
    /// Symbol label to mention, e.g. `BTCUSDT`.
    pub symbol: String,
    /// Timeframe label to mention, e.g. `15m`.
    pub timeframe: String,
}

impl Default for BannerContext {
    fn default() -> Self {
        Self {
            environment: TradingEnvironment::Testnet,
            live_requested: false,
            orders_enabled: false,
            api_keys_present: false,
            symbol: DEFAULT_SYMBOL.to_string(),
            timeframe: DEFAULT_TIMEFRAME.to_string(),
        }
    }
}

impl BannerContext {
    /// A context for `environment` with the default symbol/timeframe
    /// and every risk flag cleared.
    pub fn new(environment: TradingEnvironment) -> Self {
        Self {
            environment,
            ..Self::default()
        }
    }

    /// Sets the symbol and timeframe labels.
    pub fn with_labels(mut self, symbol: &str, timeframe: &str) -> Self {
        self.symbol = symbol.to_string();
        self.timeframe = timeframe.to_string();
        self
    }

    /// Records that live trading was requested.
    pub fn with_live_requested(mut self, requested: bool) -> Self {
        self.live_requested = requested;
        self
    }

    /// Records whether order placement claims to be enabled.
    pub fn with_orders_enabled(mut self, enabled: bool) -> Self {
        self.orders_enabled = enabled;
        self
    }

    /// Records whether API keys are present (never the keys).
    pub fn with_api_keys_present(mut self, present: bool) -> Self {
        self.api_keys_present = present;
        self
    }

    /// Every reason this context raises, most severe first.
    ///
    /// The returned list is never empty: a clean context yields
    /// exactly [`BannerReason::LiveDisabledByDesign`].
    pub fn reasons(&self) -> Vec<BannerReason> {
        let mut reasons = Vec::new();
        if self.live_requested || self.environment == TradingEnvironment::Live {
            reasons.push(BannerReason::LiveRefused);
        }
        if self.orders_enabled {
            reasons.push(BannerReason::OrdersEnabled);
        }
        if self.api_keys_present {
            reasons.push(BannerReason::ApiKeysPresent);
        }
        if self.environment == TradingEnvironment::Unknown {
            reasons.push(BannerReason::EnvironmentUnknown);
        }
        if self.environment == TradingEnvironment::Fixture {
            reasons.push(BannerReason::FixtureData);
        }
        if reasons.is_empty() {
            reasons.push(BannerReason::LiveDisabledByDesign);
        }
        reasons
    }

    /// The single most important reason, used for headline and code.
    pub fn primary_reason(&self) -> BannerReason {
        // `reasons` is documented non-empty and ordered most severe
        // first; the fallback keeps this panic-free regardless.
        self.reasons()
            .first()
            .copied()
            .unwrap_or(BannerReason::LiveDisabledByDesign)
    }

    /// Overall severity: the maximum over all raised reasons.
    pub fn severity(&self) -> BannerSeverity {
        self.reasons()
            .iter()
            .fold(BannerSeverity::Info, |acc, reason| {
                acc.max_of(reason.severity())
            })
    }
}

/// A fully-decided banner, ready for the renderer to draw.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LiveBanner {
    /// Severity driving colour, ordering, and blocking behaviour.
    pub severity: BannerSeverity,
    /// Primary reason behind the banner.
    pub reason: BannerReason,
    /// Stable machine-readable code (see the `CODE_*` constants).
    pub code: &'static str,
    /// One-line headline.
    pub headline: String,
    /// Explanatory body text, safe to show verbatim.
    pub body: String,
    /// Optional label for an acknowledgement / remedy button.
    pub action_label: Option<String>,
    /// Whether the user is allowed to dismiss this banner.
    pub dismissible: bool,
    /// Whether the user has dismissed it (only possible when
    /// `dismissible` is true).
    pub dismissed: bool,
}

impl Default for LiveBanner {
    fn default() -> Self {
        banner_for(&BannerContext::default())
    }
}

impl LiveBanner {
    /// Whether the banner should currently be drawn.
    pub fn is_visible(&self) -> bool {
        !self.dismissed
    }

    /// Whether this banner blocks proceeding as configured.
    pub fn is_blocking(&self) -> bool {
        self.is_visible() && self.severity.is_blocking()
    }

    /// Semantic theme token for the renderer (see
    /// [`BannerSeverity::theme_token`]).
    pub fn theme_token(&self) -> &'static str {
        self.severity.theme_token()
    }

    /// Returns the banner marked dismissed, if dismissal is allowed.
    /// Non-dismissible banners are returned unchanged.
    pub fn dismiss(mut self) -> Self {
        if self.dismissible {
            self.dismissed = true;
        }
        self
    }

    /// Raises the severity to at least `floor`, never lowering it.
    /// Escalating to critical also revokes dismissibility.
    pub fn escalated_to(mut self, floor: BannerSeverity) -> Self {
        self.severity = self.severity.max_of(floor);
        if self.severity.is_blocking() {
            self.dismissible = false;
            self.dismissed = false;
        }
        self
    }

    /// Single-line rendering for logs, status bars, and tooltips.
    pub fn single_line(&self) -> String {
        let label = self.severity.label();
        let headline = &self.headline;
        let body = &self.body;
        format!("[{label}] {headline}: {body}")
    }

    /// Text a screen reader should announce for this banner.
    pub fn accessibility_label(&self) -> String {
        let label = self.severity.label();
        let headline = &self.headline;
        let body = &self.body;
        format!("{label} banner. {headline}. {body}")
    }

    /// Headline truncated to at most `max_chars` characters on a
    /// character boundary, with an ellipsis when truncation happens.
    /// A `max_chars` of zero yields an empty string.
    pub fn truncated_headline(&self, max_chars: usize) -> String {
        truncate_chars(&self.headline, max_chars)
    }
}

/// Sanitises a caller-supplied label for display inside banner text.
///
/// Control characters are dropped, runs of whitespace collapse to a
/// single space, the result is trimmed and capped at
/// [`MAX_LABEL_CHARS`] characters, and an empty result falls back to
/// `fallback`. This keeps untrusted label text from breaking layout
/// or smuggling line breaks into logs.
pub fn sanitize_label(raw: &str, fallback: &str) -> String {
    let mut cleaned = String::new();
    let mut pending_space = false;
    for ch in raw.chars() {
        if ch.is_control() {
            continue;
        }
        if ch.is_whitespace() {
            pending_space = !cleaned.is_empty();
            continue;
        }
        if pending_space {
            cleaned.push(' ');
            pending_space = false;
        }
        cleaned.push(ch);
    }
    let capped = truncate_chars(&cleaned, MAX_LABEL_CHARS);
    if capped.is_empty() {
        fallback.to_string()
    } else {
        capped
    }
}

/// Truncates `text` to at most `max_chars` characters.
///
/// When truncation occurs and there is room, the final character is
/// replaced with an ellipsis so the shortening is visible. Never
/// splits a multi-byte character and never panics.
pub fn truncate_chars(text: &str, max_chars: usize) -> String {
    if max_chars == 0 {
        return String::new();
    }
    let total = text.chars().count();
    if total <= max_chars {
        return text.to_string();
    }
    if max_chars == 1 {
        return "…".to_string();
    }
    let keep = max_chars.saturating_sub(1);
    let mut out: String = text.chars().take(keep).collect();
    out.push('…');
    out
}

/// Builds the banner for a context. This is the module's main entry
/// point; it is total (every context yields a banner) and pure.
pub fn banner_for(context: &BannerContext) -> LiveBanner {
    let symbol = sanitize_label(&context.symbol, DEFAULT_SYMBOL);
    let timeframe = sanitize_label(&context.timeframe, DEFAULT_TIMEFRAME);
    let reasons = context.reasons();
    let primary = context.primary_reason();
    let severity = context.severity();

    let headline = headline_for(primary, context.environment).to_string();
    let mut body = body_for(primary, context.environment, &symbol, &timeframe);

    // Mention every additional reason so a critical headline never
    // hides a second safety-relevant fact.
    for reason in reasons.iter().skip(1) {
        let note = secondary_note(*reason);
        body.push(' ');
        body.push_str(note);
    }

    LiveBanner {
        severity,
        reason: primary,
        code: primary.code(),
        headline,
        body,
        action_label: action_label_for(primary).map(str::to_string),
        dismissible: primary.is_dismissible() && !severity.is_blocking(),
        dismissed: false,
    }
}

/// Picks the most severe visible banner from a slice, keeping the
/// earliest on ties. Returns `None` for an empty slice or when every
/// banner has been dismissed.
pub fn most_severe(banners: &[LiveBanner]) -> Option<&LiveBanner> {
    let mut best: Option<&LiveBanner> = None;
    for banner in banners.iter().filter(|banner| banner.is_visible()) {
        let replace = match best {
            None => true,
            Some(current) => banner.severity > current.severity,
        };
        if replace {
            best = Some(banner);
        }
    }
    best
}

/// Counts visible banners at or above `floor` severity.
pub fn count_at_least(banners: &[LiveBanner], floor: BannerSeverity) -> usize {
    banners
        .iter()
        .filter(|banner| banner.is_visible() && banner.severity >= floor)
        .count()
}

/// Headline text for a primary reason. Kept free of symbol labels so
/// headlines stay short and stable for snapshot-style tests.
pub fn headline_for(reason: BannerReason, environment: TradingEnvironment) -> &'static str {
    match reason {
        BannerReason::LiveRefused => "Live trading is disabled",
        BannerReason::OrdersEnabled => "Orders are disabled in this build",
        BannerReason::ApiKeysPresent => "API keys are not needed here",
        BannerReason::EnvironmentUnknown => "Environment not recognised",
        BannerReason::FixtureData => "Showing synthetic fixture data",
        BannerReason::LiveDisabledByDesign => match environment {
            TradingEnvironment::Paper => "Paper trading — live trading is disabled",
            TradingEnvironment::Fixture => "Fixture data — live trading is disabled",
            _ => "Testnet only — live trading is disabled",
        },
    }
}

/// Body text for a primary reason, mentioning the sanitised symbol
/// and timeframe where that helps the user confirm what they see.
pub fn body_for(
    reason: BannerReason,
    environment: TradingEnvironment,
    symbol: &str,
    timeframe: &str,
) -> String {
    match reason {
        BannerReason::LiveRefused => format!(
            "Live trading was requested, but this build refuses it. \
             It runs against the Binance Spot testnet only, needs no \
             API keys, and places no orders. Showing {symbol} on the \
             {timeframe} timeframe in testnet mode instead."
        ),
        BannerReason::OrdersEnabled => format!(
            "Order placement is switched on somewhere, but this build \
             must never place orders. The flag is ignored. Market \
             data for {symbol} ({timeframe}) remains view-only."
        ),
        BannerReason::ApiKeysPresent => format!(
            "API keys were found in the environment, but this build \
             never uses them: testnet market data for {symbol} \
             ({timeframe}) needs no keys and no orders are placed. \
             Remove the keys to clear this warning."
        ),
        BannerReason::EnvironmentUnknown => format!(
            "The current environment could not be recognised, so it \
             is treated as untrusted. Only the Binance Spot testnet \
             is supported; live trading is disabled and no orders \
             are placed. Showing {symbol} ({timeframe}) view-only."
        ),
        BannerReason::FixtureData => format!(
            "The {symbol} ({timeframe}) candles on screen come from \
             a synthetic, testnet-shaped fixture, not from a live \
             market. Do not treat them as real prices. Live trading \
             is disabled and no orders are placed."
        ),
        BannerReason::LiveDisabledByDesign => match environment {
            TradingEnvironment::Paper => format!(
                "You are paper trading {symbol} on the {timeframe} \
                 timeframe. No real funds are involved, live trading \
                 is disabled, and no orders leave this app."
            ),
            _ => format!(
                "Connected to the Binance Spot testnet for {symbol} \
                 on the {timeframe} timeframe. Live trading is \
                 disabled, no API keys are needed, and no orders \
                 are placed."
            ),
        },
    }
}

/// One-sentence note appended to the body for a secondary reason.
pub fn secondary_note(reason: BannerReason) -> &'static str {
    match reason {
        BannerReason::LiveRefused => "Live trading is refused.",
        BannerReason::OrdersEnabled => "Order placement is also switched on and is ignored.",
        BannerReason::ApiKeysPresent => "Unused API keys are also present; please remove them.",
        BannerReason::EnvironmentUnknown => "The environment is also unrecognised.",
        BannerReason::FixtureData => "The data is also a synthetic fixture.",
        BannerReason::LiveDisabledByDesign => "Live trading is disabled by design.",
    }
}

/// Label for the banner's action button, when one makes sense.
pub fn action_label_for(reason: BannerReason) -> Option<&'static str> {
    match reason {
        BannerReason::LiveRefused => Some("Stay on testnet"),
        BannerReason::OrdersEnabled => Some("Keep orders disabled"),
        BannerReason::ApiKeysPresent => Some("Remove API keys"),
        BannerReason::EnvironmentUnknown => Some("Use testnet"),
        BannerReason::FixtureData => Some("Understood"),
        BannerReason::LiveDisabledByDesign => Some("Dismiss"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_context_is_info_testnet_banner() {
        let banner = banner_for(&BannerContext::default());
        assert_eq!(banner.severity, BannerSeverity::Info);
        assert_eq!(banner.reason, BannerReason::LiveDisabledByDesign);
        assert_eq!(banner.code, CODE_LIVE_DISABLED);
        assert!(banner.headline.contains("Testnet only"));
        assert!(banner.body.contains("BTCUSDT"));
        assert!(banner.body.contains("15m"));
        assert!(banner.dismissible);
        assert!(banner.is_visible());
        assert!(!banner.is_blocking());
    }

    #[test]
    fn live_request_is_critical_and_not_dismissible() {
        let context = BannerContext::default().with_live_requested(true);
        let banner = banner_for(&context);
        assert_eq!(banner.severity, BannerSeverity::Critical);
        assert_eq!(banner.code, CODE_LIVE_REFUSED);
        assert!(banner.is_blocking());
        assert!(!banner.dismissible);
        // Attempting to dismiss a refusal changes nothing.
        let after = banner.dismiss();
        assert!(after.is_visible());
    }

    #[test]
    fn live_environment_is_refused_even_without_request() {
        let context = BannerContext::new(TradingEnvironment::Live);
        assert_eq!(context.severity(), BannerSeverity::Critical);
        assert_eq!(context.primary_reason(), BannerReason::LiveRefused);
        assert!(!TradingEnvironment::Live.is_permitted());
        assert!(TradingEnvironment::Testnet.is_permitted());
    }

    #[test]
    fn orders_enabled_is_critical_and_mentions_secondary_reasons() {
        let context = BannerContext::default()
            .with_orders_enabled(true)
            .with_api_keys_present(true);
        let banner = banner_for(&context);
        assert_eq!(banner.severity, BannerSeverity::Critical);
        assert_eq!(banner.reason, BannerReason::OrdersEnabled);
        assert!(banner.body.contains("API keys"));
        assert_eq!(context.reasons().len(), 2);
    }

    #[test]
    fn api_keys_alone_warn_and_stay_visible() {
        let context = BannerContext::default().with_api_keys_present(true);
        let banner = banner_for(&context);
        assert_eq!(banner.severity, BannerSeverity::Warning);
        assert_eq!(banner.code, CODE_KEYS_UNEXPECTED);
        assert_eq!(banner.action_label.as_deref(), Some("Remove API keys"));
        assert!(!banner.dismissible);
        assert!(!banner.is_blocking());
    }

    #[test]
    fn fixture_data_warns_and_can_be_dismissed() {
        let context = BannerContext::new(TradingEnvironment::Fixture);
        let banner = banner_for(&context);
        assert_eq!(banner.severity, BannerSeverity::Warning);
        assert!(banner.headline.contains("synthetic fixture"));
        assert!(banner.body.contains("not from a live"));
        let dismissed = banner.dismiss();
        assert!(!dismissed.is_visible());
    }

    #[test]
    fn unknown_environment_warns() {
        let banner = banner_for(&BannerContext::new(TradingEnvironment::Unknown));
        assert_eq!(banner.severity, BannerSeverity::Warning);
        assert_eq!(banner.code, CODE_ENVIRONMENT_UNKNOWN);
        assert!(banner.body.contains("untrusted"));
    }

    #[test]
    fn labels_are_sanitised_and_capped() {
        assert_eq!(sanitize_label("  BTC\nUSDT\t", "X"), "BTC USDT");
        assert_eq!(sanitize_label("", DEFAULT_SYMBOL), "BTCUSDT");
        assert_eq!(sanitize_label("\u{0007}\u{001b}", "fallback"), "fallback");
        let long = "A".repeat(64);
        let capped = sanitize_label(&long, "X");
        assert_eq!(capped.chars().count(), MAX_LABEL_CHARS);
        assert!(capped.ends_with('…'));
    }

    #[test]
    fn truncation_respects_char_boundaries() {
        assert_eq!(truncate_chars("héllo", 0), "");
        assert_eq!(truncate_chars("héllo", 1), "…");
        assert_eq!(truncate_chars("héllo", 3), "hé…");
        assert_eq!(truncate_chars("héllo", 99), "héllo");
        let banner = LiveBanner::default();
        assert_eq!(banner.truncated_headline(4).chars().count(), 4);
    }

    #[test]
    fn severity_ordering_and_escalation() {
        assert!(BannerSeverity::Info < BannerSeverity::Warning);
        assert!(BannerSeverity::Warning < BannerSeverity::Critical);
        assert_eq!(
            BannerSeverity::Info.max_of(BannerSeverity::Warning),
            BannerSeverity::Warning
        );
        let escalated = LiveBanner::default()
            .dismiss()
            .escalated_to(BannerSeverity::Critical);
        assert_eq!(escalated.severity, BannerSeverity::Critical);
        assert!(escalated.is_visible());
        assert!(!escalated.dismissible);
        assert_eq!(escalated.theme_token(), "banner.critical");
    }

    #[test]
    fn most_severe_picks_earliest_highest_visible() {
        let info = banner_for(&BannerContext::default());
        let warning = banner_for(&BannerContext::new(TradingEnvironment::Fixture));
        let critical = banner_for(&BannerContext::default().with_live_requested(true));
        let banners = vec![info, warning.clone(), critical];
        let picked = most_severe(&banners).expect("a banner is visible");
        assert_eq!(picked.severity, BannerSeverity::Critical);
        assert_eq!(count_at_least(&banners, BannerSeverity::Warning), 2);
        assert!(most_severe(&[]).is_none());
        let hidden = vec![warning.dismiss()];
        assert!(most_severe(&hidden).is_none());
    }

    #[test]
    fn single_line_and_accessibility_text_are_complete() {
        let banner = banner_for(&BannerContext::default().with_labels("ETHUSDT", "1h"));
        let line = banner.single_line();
        assert!(line.starts_with("[Info] "));
        assert!(line.contains("ETHUSDT"));
        let spoken = banner.accessibility_label();
        assert!(spoken.starts_with("Info banner. "));
        assert!(spoken.contains("1h"));
    }
}
