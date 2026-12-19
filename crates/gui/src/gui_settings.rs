//! Settings model for the Trading Bot Expert graphical interface.
//!
//! This module is deliberately self-contained and uses only the standard
//! library. It models display and interaction preferences, validates them
//! before they are applied, and converts them to and from a small
//! `key=value` text format suitable for a local configuration file.
//!
//! Safety boundary: the only exchange endpoint accepted here is the Binance
//! Spot testnet endpoint. There are no API-key fields, no live-trading
//! switches, and no network calls in this module. Settings therefore cannot
//! be used to place live orders or to claim any trading performance.

use std::fmt;

/// Minimum accepted user-interface refresh interval, in milliseconds.
pub const MIN_REFRESH_INTERVAL_MS: u32 = 250;
/// Maximum accepted user-interface refresh interval, in milliseconds.
pub const MAX_REFRESH_INTERVAL_MS: u32 = 60_000;
/// Minimum accepted font scale relative to the platform default.
pub const MIN_FONT_SCALE: f32 = 0.75;
/// Maximum accepted font scale relative to the platform default.
pub const MAX_FONT_SCALE: f32 = 2.0;
/// Minimum accepted initial window width, in pixels.
pub const MIN_WINDOW_WIDTH: u32 = 640;
/// Maximum accepted initial window width, in pixels.
pub const MAX_WINDOW_WIDTH: u32 = 7_680;
/// Minimum accepted initial window height, in pixels.
pub const MIN_WINDOW_HEIGHT: u32 = 480;
/// Maximum accepted initial window height, in pixels.
pub const MAX_WINDOW_HEIGHT: u32 = 4_320;
/// Maximum number of symbols kept in the watchlist.
pub const MAX_WATCHLIST_SYMBOLS: usize = 50;
/// Minimum accepted symbol length, in characters.
pub const MIN_SYMBOL_LEN: usize = 3;
/// Maximum accepted symbol length, in characters.
pub const MAX_SYMBOL_LEN: usize = 20;
/// Maximum accepted number of decimal places for displayed prices.
pub const MAX_PRICE_DECIMAL_PLACES: u8 = 8;
/// The only REST base URL accepted by these settings: Binance Spot testnet.
pub const TESTNET_REST_BASE_URL: &str = "https://testnet.binance.vision";

/// Colour theme used by the graphical interface.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Theme {
    /// Light background with dark text.
    Light,
    /// Dark background with light text.
    #[default]
    Dark,
    /// Follow the operating-system theme where the platform supports it.
    System,
}

impl Theme {
    /// Returns every theme in a stable display order.
    #[must_use]
    pub fn all() -> &'static [Self] {
        &[Self::Light, Self::Dark, Self::System]
    }

    /// Returns the stable configuration name for this theme.
    #[must_use]
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Light => "light",
            Self::Dark => "dark",
            Self::System => "system",
        }
    }

    /// Parses a theme name, ignoring surrounding whitespace and letter case.
    pub fn from_name(name: &str) -> Option<Self> {
        match name.trim().to_ascii_lowercase().as_str() {
            "light" => Some(Self::Light),
            "dark" => Some(Self::Dark),
            "system" => Some(Self::System),
            _ => None,
        }
    }
}

/// Spacing density used by panels and tables.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Density {
    /// Generous spacing, easier to scan.
    #[default]
    Comfortable,
    /// Tighter spacing, showing more rows at once.
    Compact,
}

impl Density {
    /// Returns every density in a stable display order.
    #[must_use]
    pub fn all() -> &'static [Self] {
        &[Self::Comfortable, Self::Compact]
    }

    /// Returns the stable configuration name for this density.
    #[must_use]
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Comfortable => "comfortable",
            Self::Compact => "compact",
        }
    }

    /// Parses a density name, ignoring surrounding whitespace and letter case.
    pub fn from_name(name: &str) -> Option<Self> {
        match name.trim().to_ascii_lowercase().as_str() {
            "comfortable" => Some(Self::Comfortable),
            "compact" => Some(Self::Compact),
            _ => None,
        }
    }
}

/// Candle timeframe initially shown on the chart.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ChartTimeframe {
    /// One-minute candles.
    OneMinute,
    /// Five-minute candles.
    FiveMinutes,
    /// Fifteen-minute candles.
    FifteenMinutes,
    /// One-hour candles.
    #[default]
    OneHour,
    /// Four-hour candles.
    FourHours,
    /// One-day candles.
    OneDay,
}

impl ChartTimeframe {
    /// Returns every timeframe in a stable display order.
    #[must_use]
    pub fn all() -> &'static [Self] {
        &[
            Self::OneMinute,
            Self::FiveMinutes,
            Self::FifteenMinutes,
            Self::OneHour,
            Self::FourHours,
            Self::OneDay,
        ]
    }

    /// Returns the stable configuration name for this timeframe.
    #[must_use]
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::OneMinute => "1m",
            Self::FiveMinutes => "5m",
            Self::FifteenMinutes => "15m",
            Self::OneHour => "1h",
            Self::FourHours => "4h",
            Self::OneDay => "1d",
        }
    }

    /// Parses a timeframe name, ignoring surrounding whitespace and case.
    pub fn from_name(name: &str) -> Option<Self> {
        match name.trim().to_ascii_lowercase().as_str() {
            "1m" => Some(Self::OneMinute),
            "5m" => Some(Self::FiveMinutes),
            "15m" => Some(Self::FifteenMinutes),
            "1h" => Some(Self::OneHour),
            "4h" => Some(Self::FourHours),
            "1d" => Some(Self::OneDay),
            _ => None,
        }
    }

    /// Returns the length of one candle in seconds.
    #[must_use]
    pub fn seconds(&self) -> u32 {
        match self {
            Self::OneMinute => 60,
            Self::FiveMinutes => 300,
            Self::FifteenMinutes => 900,
            Self::OneHour => 3_600,
            Self::FourHours => 14_400,
            Self::OneDay => 86_400,
        }
    }
}

/// A single problem found while validating or parsing [`GuiSettings`].
#[derive(Debug, Clone, PartialEq)]
pub enum ValidationError {
    /// The refresh interval is outside the accepted range.
    RefreshIntervalOutOfRange {
        /// The rejected value, in milliseconds.
        value: u32,
        /// The smallest accepted value, in milliseconds.
        min: u32,
        /// The largest accepted value, in milliseconds.
        max: u32,
    },
    /// The font scale is not finite or is outside the accepted range.
    FontScaleOutOfRange {
        /// The rejected font scale.
        value: f32,
        /// The smallest accepted font scale.
        min: f32,
        /// The largest accepted font scale.
        max: f32,
    },
    /// The initial window width is outside the accepted range.
    WindowWidthOutOfRange {
        /// The rejected width, in pixels.
        value: u32,
        /// The smallest accepted width, in pixels.
        min: u32,
        /// The largest accepted width, in pixels.
        max: u32,
    },
    /// The initial window height is outside the accepted range.
    WindowHeightOutOfRange {
        /// The rejected height, in pixels.
        value: u32,
        /// The smallest accepted height, in pixels.
        min: u32,
        /// The largest accepted height, in pixels.
        max: u32,
    },
    /// Too many price decimal places were requested.
    PriceDecimalPlacesOutOfRange {
        /// The rejected number of decimal places.
        value: u8,
        /// The largest accepted number of decimal places.
        max: u8,
    },
    /// A symbol is empty, the wrong length, or has invalid characters.
    InvalidSymbol {
        /// The rejected symbol text.
        symbol: String,
        /// A short, stable explanation of the problem.
        reason: &'static str,
    },
    /// The same symbol appears more than once in the watchlist.
    DuplicateSymbol {
        /// The duplicated symbol, in normalized form.
        symbol: String,
    },
    /// The watchlist holds more symbols than the interface supports.
    WatchlistTooLarge {
        /// The rejected symbol count.
        count: usize,
        /// The largest accepted symbol count.
        max: usize,
    },
    /// Testnet-only mode was switched off, which is not permitted.
    TestnetOnlyRequired,
    /// The REST base URL is empty.
    EmptyEndpoint,
    /// The REST base URL is not the Binance Spot testnet endpoint.
    NonTestnetEndpoint {
        /// The rejected endpoint text.
        endpoint: String,
    },
    /// Sound was enabled while notifications were disabled.
    SoundWithoutNotifications,
    /// A line of configuration text could not be parsed.
    ParseError {
        /// The one-based line number of the problem.
        line: usize,
        /// A human-readable explanation of the problem.
        message: String,
    },
}

impl fmt::Display for ValidationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::RefreshIntervalOutOfRange { value, min, max } => write!(
                f,
                "refresh interval {value} ms is outside {min}..={max} ms"
            ),
            Self::FontScaleOutOfRange { value, min, max } => {
                write!(f, "font scale {value} is outside {min}..={max}")
            }
            Self::WindowWidthOutOfRange { value, min, max } => {
                write!(f, "window width {value} is outside {min}..={max}")
            }
            Self::WindowHeightOutOfRange { value, min, max } => {
                write!(f, "window height {value} is outside {min}..={max}")
            }
            Self::PriceDecimalPlacesOutOfRange { value, max } => {
                write!(f, "price decimal places {value} exceeds {max}")
            }
            Self::InvalidSymbol { symbol, reason } => {
                write!(f, "invalid symbol {symbol:?}: {reason}")
            }
            Self::DuplicateSymbol { symbol } => {
                write!(f, "duplicate watchlist symbol {symbol}")
            }
            Self::WatchlistTooLarge { count, max } => {
                write!(f, "watchlist has {count} symbols, maximum is {max}")
            }
            Self::TestnetOnlyRequired => {
                write!(f, "testnet-only mode must stay enabled")
            }
            Self::EmptyEndpoint => write!(f, "REST base URL must not be empty"),
            Self::NonTestnetEndpoint { endpoint } => write!(
                f,
                "REST base URL {endpoint:?} is not the Binance Spot testnet endpoint"
            ),
            Self::SoundWithoutNotifications => {
                write!(f, "sound requires notifications to be enabled")
            }
            Self::ParseError { line, message } => {
                write!(f, "configuration line {line}: {message}")
            }
        }
    }
}

impl std::error::Error for ValidationError {}

/// Validates one symbol in its stored, normalized form.
///
/// A valid symbol is 3 to 20 ASCII letters or digits, all uppercase, with no
/// surrounding whitespace. Use [`normalize_symbol`] for raw user input.
pub fn validate_symbol(symbol: &str) -> Result<(), ValidationError> {
    if symbol.is_empty() {
        return Err(ValidationError::InvalidSymbol {
            symbol: symbol.to_string(),
            reason: "symbol must not be empty",
        });
    }
    if symbol.trim() != symbol {
        return Err(ValidationError::InvalidSymbol {
            symbol: symbol.to_string(),
            reason: "symbol must not have surrounding whitespace",
        });
    }
    let length = symbol.chars().count();
    if !(MIN_SYMBOL_LEN..=MAX_SYMBOL_LEN).contains(&length) {
        return Err(ValidationError::InvalidSymbol {
            symbol: symbol.to_string(),
            reason: "symbol length is outside the accepted range",
        });
    }
    if !symbol.chars().all(|c| c.is_ascii_alphanumeric()) {
        return Err(ValidationError::InvalidSymbol {
            symbol: symbol.to_string(),
            reason: "symbol must contain only ASCII letters and digits",
        });
    }
    if symbol.chars().any(|c| c.is_ascii_lowercase()) {
        return Err(ValidationError::InvalidSymbol {
            symbol: symbol.to_string(),
            reason: "symbol must be uppercase",
        });
    }
    Ok(())
}

/// Normalizes raw user input into a stored symbol, if it can be one.
///
/// Surrounding whitespace is removed and letters are uppercased. Empty,
/// too-short, too-long, or otherwise invalid input returns `None` instead of
/// panicking.
pub fn normalize_symbol(input: &str) -> Option<String> {
    let candidate = input.trim().to_ascii_uppercase();
    if validate_symbol(&candidate).is_ok() {
        Some(candidate)
    } else {
        None
    }
}

/// Returns `true` only for the Binance Spot testnet REST base URL.
///
/// One or more trailing slashes are tolerated; every other host, scheme, or
/// path is rejected.
#[must_use]
pub fn is_testnet_endpoint(endpoint: &str) -> bool {
    let trimmed = endpoint.trim().trim_end_matches('/');
    trimmed == TESTNET_REST_BASE_URL
}

/// Parses a boolean configuration value.
///
/// Accepts `true`/`false`, `yes`/`no`, `on`/`off`, and `1`/`0`, ignoring
/// surrounding whitespace and letter case. Anything else returns `None`.
pub fn parse_bool_setting(value: &str) -> Option<bool> {
    match value.trim().to_ascii_lowercase().as_str() {
        "true" | "yes" | "on" | "1" => Some(true),
        "false" | "no" | "off" | "0" => Some(false),
        _ => None,
    }
}

/// Builds a [`ValidationError::ParseError`] for an invalid value for `key`.
#[must_use]
pub fn config_parse_error(line: usize, key: &str) -> ValidationError {
    ValidationError::ParseError {
        line,
        message: format!("invalid value for {key}"),
    }
}

/// Display and interaction settings for the graphical interface.
///
/// All fields are public so the interface layer can bind controls directly,
/// but callers should run [`GuiSettings::validate`] (or use the checked
/// setters) before applying or persisting a value. The default value is
/// valid and points at the Binance Spot testnet only.
#[derive(Debug, Clone, PartialEq)]
pub struct GuiSettings {
    /// Colour theme.
    pub theme: Theme,
    /// Panel and table spacing density.
    pub density: Density,
    /// Candle timeframe shown when the chart first opens.
    pub timeframe: ChartTimeframe,
    /// How often live panels refresh, in milliseconds.
    pub refresh_interval_ms: u32,
    /// Font scale relative to the platform default.
    pub font_scale: f32,
    /// Initial window width, in pixels.
    pub window_width: u32,
    /// Initial window height, in pixels.
    pub window_height: u32,
    /// Whether the chart grid is drawn.
    pub show_grid: bool,
    /// Whether the volume pane is drawn under the chart.
    pub show_volume: bool,
    /// Whether the order-book panel is shown.
    pub show_order_book: bool,
    /// Whether actions ask for confirmation before running.
    pub confirm_before_action: bool,
    /// Whether desktop notifications are enabled.
    pub notifications_enabled: bool,
    /// Whether notifications also play a sound.
    pub sound_enabled: bool,
    /// Decimal places used when formatting displayed prices.
    pub price_decimal_places: u8,
    /// Symbol selected when the interface first opens.
    pub default_symbol: String,
    /// Symbols pinned in the watchlist, in display order.
    pub watchlist: Vec<String>,
    /// Safety switch that must remain `true`: testnet use only.
    pub testnet_only: bool,
    /// REST base URL; only the Binance Spot testnet URL is accepted.
    pub rest_base_url: String,
}

impl Default for GuiSettings {
    fn default() -> Self {
        Self {
            theme: Theme::Dark,
            density: Density::Comfortable,
            timeframe: ChartTimeframe::OneHour,
            refresh_interval_ms: 1_000,
            font_scale: 1.0,
            window_width: 1_280,
            window_height: 800,
            show_grid: true,
            show_volume: true,
            show_order_book: true,
            confirm_before_action: true,
            notifications_enabled: true,
            sound_enabled: false,
            price_decimal_places: 2,
            default_symbol: "BTCUSDT".to_string(),
            watchlist: vec!["BTCUSDT".to_string(), "ETHUSDT".to_string()],
            testnet_only: true,
            rest_base_url: TESTNET_REST_BASE_URL.to_string(),
        }
    }
}

impl GuiSettings {
    /// Creates the default settings. Equivalent to [`GuiSettings::default`].
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Validates every field, collecting all problems instead of stopping
    /// at the first one, so the interface can show them together.
    pub fn validate(&self) -> Result<(), Vec<ValidationError>> {
        let mut errors: Vec<ValidationError> = Vec::new();

        if !(MIN_REFRESH_INTERVAL_MS..=MAX_REFRESH_INTERVAL_MS)
            .contains(&self.refresh_interval_ms)
        {
            errors.push(ValidationError::RefreshIntervalOutOfRange {
                value: self.refresh_interval_ms,
                min: MIN_REFRESH_INTERVAL_MS,
                max: MAX_REFRESH_INTERVAL_MS,
            });
        }
        if !self.font_scale.is_finite()
            || !(MIN_FONT_SCALE..=MAX_FONT_SCALE).contains(&self.font_scale)
        {
            errors.push(ValidationError::FontScaleOutOfRange {
                value: self.font_scale,
                min: MIN_FONT_SCALE,
                max: MAX_FONT_SCALE,
            });
        }
        if !(MIN_WINDOW_WIDTH..=MAX_WINDOW_WIDTH).contains(&self.window_width) {
            errors.push(ValidationError::WindowWidthOutOfRange {
                value: self.window_width,
                min: MIN_WINDOW_WIDTH,
                max: MAX_WINDOW_WIDTH,
            });
        }
        if !(MIN_WINDOW_HEIGHT..=MAX_WINDOW_HEIGHT).contains(&self.window_height) {
            errors.push(ValidationError::WindowHeightOutOfRange {
                value: self.window_height,
                min: MIN_WINDOW_HEIGHT,
                max: MAX_WINDOW_HEIGHT,
            });
        }
        if self.price_decimal_places > MAX_PRICE_DECIMAL_PLACES {
            errors.push(ValidationError::PriceDecimalPlacesOutOfRange {
                value: self.price_decimal_places,
                max: MAX_PRICE_DECIMAL_PLACES,
            });
        }
        if let Err(error) = validate_symbol(&self.default_symbol) {
            errors.push(error);
        }
        if self.watchlist.len() > MAX_WATCHLIST_SYMBOLS {
            errors.push(ValidationError::WatchlistTooLarge {
                count: self.watchlist.len(),
                max: MAX_WATCHLIST_SYMBOLS,
            });
        }
        let mut seen: Vec<String> = Vec::new();
        for symbol in &self.watchlist {
            if let Err(error) = validate_symbol(symbol) {
                errors.push(error);
                continue;
            }
            if seen.iter().any(|known| known == symbol) {
                errors.push(ValidationError::DuplicateSymbol {
                    symbol: symbol.clone(),
                });
            } else {
                seen.push(symbol.clone());
            }
        }
        if !self.testnet_only {
            errors.push(ValidationError::TestnetOnlyRequired);
        }
        if self.rest_base_url.trim().is_empty() {
            errors.push(ValidationError::EmptyEndpoint);
        } else if !is_testnet_endpoint(&self.rest_base_url) {
            errors.push(ValidationError::NonTestnetEndpoint {
                endpoint: self.rest_base_url.clone(),
            });
        }
        if self.sound_enabled && !self.notifications_enabled {
            errors.push(ValidationError::SoundWithoutNotifications);
        }

        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors)
        }
    }

    /// Returns `true` when [`GuiSettings::validate`] finds no problems.
    #[must_use]
    pub fn is_valid(&self) -> bool {
        self.validate().is_ok()
    }

    /// Returns a repaired copy of these settings.
    ///
    /// Symbols are normalized and de-duplicated (invalid entries dropped),
    /// numeric fields are clamped into range, a non-finite font scale resets
    /// to `1.0`, sound is switched off if notifications are off, and the
    /// safety fields are forced back to testnet-only with the testnet
    /// endpoint. The original value is left unchanged.
    #[must_use]
    pub fn normalized(&self) -> Self {
        let mut result = self.clone();

        result.refresh_interval_ms = result
            .refresh_interval_ms
            .clamp(MIN_REFRESH_INTERVAL_MS, MAX_REFRESH_INTERVAL_MS);
        result.font_scale = if result.font_scale.is_finite() {
            result.font_scale.clamp(MIN_FONT_SCALE, MAX_FONT_SCALE)
        } else {
            1.0
        };
        result.window_width = result
            .window_width
            .clamp(MIN_WINDOW_WIDTH, MAX_WINDOW_WIDTH);
        result.window_height = result
            .window_height
            .clamp(MIN_WINDOW_HEIGHT, MAX_WINDOW_HEIGHT);
        result.price_decimal_places =
            result.price_decimal_places.min(MAX_PRICE_DECIMAL_PLACES);

        let mut watchlist: Vec<String> = Vec::new();
        for symbol in &self.watchlist {
            if let Some(normalized) = normalize_symbol(symbol) {
                if !watchlist.iter().any(|known| known == &normalized) {
                    watchlist.push(normalized);
                }
            }
            if watchlist.len() >= MAX_WATCHLIST_SYMBOLS {
                break;
            }
        }
        result.watchlist = watchlist;

        result.default_symbol = match normalize_symbol(&self.default_symbol) {
            Some(symbol) => symbol,
            None => result
                .watchlist
                .first()
                .cloned()
                .unwrap_or_else(|| "BTCUSDT".to_string()),
        };

        if result.sound_enabled && !result.notifications_enabled {
            result.sound_enabled = false;
        }
        result.testnet_only = true;
        result.rest_base_url = TESTNET_REST_BASE_URL.to_string();
        result
    }

    /// Sets the refresh interval if it is in range, leaving the old value
    /// untouched otherwise.
    pub fn set_refresh_interval_ms(
        &mut self,
        value: u32,
    ) -> Result<(), ValidationError> {
        if !(MIN_REFRESH_INTERVAL_MS..=MAX_REFRESH_INTERVAL_MS).contains(&value) {
            return Err(ValidationError::RefreshIntervalOutOfRange {
                value,
                min: MIN_REFRESH_INTERVAL_MS,
                max: MAX_REFRESH_INTERVAL_MS,
            });
        }
        self.refresh_interval_ms = value;
        Ok(())
    }

    /// Sets the font scale if it is finite and in range, leaving the old
    /// value untouched otherwise.
    pub fn set_font_scale(&mut self, value: f32) -> Result<(), ValidationError> {
        if !value.is_finite() || !(MIN_FONT_SCALE..=MAX_FONT_SCALE).contains(&value) {
            return Err(ValidationError::FontScaleOutOfRange {
                value,
                min: MIN_FONT_SCALE,
                max: MAX_FONT_SCALE,
            });
        }
        self.font_scale = value;
        Ok(())
    }

    /// Sets the initial window size if both dimensions are in range,
    /// leaving the old size untouched otherwise.
    pub fn set_window_size(
        &mut self,
        width: u32,
        height: u32,
    ) -> Result<(), ValidationError> {
        if !(MIN_WINDOW_WIDTH..=MAX_WINDOW_WIDTH).contains(&width) {
            return Err(ValidationError::WindowWidthOutOfRange {
                value: width,
                min: MIN_WINDOW_WIDTH,
                max: MAX_WINDOW_WIDTH,
            });
        }
        if !(MIN_WINDOW_HEIGHT..=MAX_WINDOW_HEIGHT).contains(&height) {
            return Err(ValidationError::WindowHeightOutOfRange {
                value: height,
                min: MIN_WINDOW_HEIGHT,
                max: MAX_WINDOW_HEIGHT,
            });
        }
        self.window_width = width;
        self.window_height = height;
        Ok(())
    }

    /// Sets the default symbol from raw user input, normalizing it first.
    pub fn set_default_symbol(
        &mut self,
        symbol: &str,
    ) -> Result<(), ValidationError> {
        match normalize_symbol(symbol) {
            Some(normalized) => {
                self.default_symbol = normalized;
                Ok(())
            }
            None => Err(ValidationError::InvalidSymbol {
                symbol: symbol.trim().to_string(),
                reason: "symbol is not a valid trading symbol",
            }),
        }
    }

    /// Adds a symbol to the watchlist from raw user input.
    ///
    /// Returns `Ok(true)` when the symbol was added, `Ok(false)` when it was
    /// already present, and an error for invalid input or a full watchlist.
    pub fn add_to_watchlist(
        &mut self,
        symbol: &str,
    ) -> Result<bool, ValidationError> {
        let normalized = match normalize_symbol(symbol) {
            Some(value) => value,
            None => {
                return Err(ValidationError::InvalidSymbol {
                    symbol: symbol.trim().to_string(),
                    reason: "symbol is not a valid trading symbol",
                });
            }
        };
        if self.watchlist.iter().any(|known| known == &normalized) {
            return Ok(false);
        }
        if self.watchlist.len() >= MAX_WATCHLIST_SYMBOLS {
            let count = self
                .watchlist
                .len()
                .checked_add(1)
                .unwrap_or(usize::MAX);
            return Err(ValidationError::WatchlistTooLarge {
                count,
                max: MAX_WATCHLIST_SYMBOLS,
            });
        }
        self.watchlist.push(normalized);
        Ok(true)
    }

    /// Removes a symbol from the watchlist, ignoring case and whitespace.
    /// Returns `true` when a symbol was actually removed.
    pub fn remove_from_watchlist(&mut self, symbol: &str) -> bool {
        let normalized = match normalize_symbol(symbol) {
            Some(value) => value,
            None => return false,
        };
        let before = self.watchlist.len();
        self.watchlist.retain(|known| known != &normalized);
        self.watchlist.len() != before
    }

    /// Returns `true` when the watchlist contains the given symbol,
    /// ignoring case and surrounding whitespace.
    #[must_use]
    pub fn contains_symbol(&self, symbol: &str) -> bool {
        match normalize_symbol(symbol) {
            Some(normalized) => {
                self.watchlist.iter().any(|known| known == &normalized)
            }
            None => false,
        }
    }

    /// Returns the initial window area in pixels, or `None` on overflow.
    #[must_use]
    pub fn window_area_pixels(&self) -> Option<u64> {
        u64::from(self.window_width).checked_mul(u64::from(self.window_height))
    }

    /// Returns how many refreshes fit in one minute at the current
    /// interval, or `None` when the interval is zero.
    #[must_use]
    pub fn refreshes_per_minute(&self) -> Option<u32> {
        if self.refresh_interval_ms == 0 {
            None
        } else {
            Some(60_000 / self.refresh_interval_ms)
        }
    }

    /// Applies the font scale to a base size in pixels.
    ///
    /// Returns `None` for a non-finite or non-positive base size, a
    /// non-finite scale, or a result that is not finite.
    #[must_use]
    pub fn effective_font_size_px(&self, base_px: f32) -> Option<f32> {
        if !base_px.is_finite() || base_px <= 0.0 || !self.font_scale.is_finite() {
            return None;
        }
        let scaled = base_px * self.font_scale;
        if scaled.is_finite() && scaled > 0.0 {
            Some(scaled)
        } else {
            None
        }
    }

    /// Serializes the settings as `key=value` lines in a stable order.
    ///
    /// The output can be read back with [`GuiSettings::from_config_str`].
    /// It contains no credentials of any kind.
    #[must_use]
    pub fn to_config_string(&self) -> String {
        let mut out = String::new();
        out.push_str(&format!("theme={}\n", self.theme.as_str()));
        out.push_str(&format!("density={}\n", self.density.as_str()));
        out.push_str(&format!("timeframe={}\n", self.timeframe.as_str()));
        out.push_str(&format!(
            "refresh_interval_ms={}\n",
            self.refresh_interval_ms
        ));
        out.push_str(&format!("font_scale={}\n", self.font_scale));
        out.push_str(&format!("window_width={}\n", self.window_width));
        out.push_str(&format!("window_height={}\n", self.window_height));
        out.push_str(&format!("show_grid={}\n", self.show_grid));
        out.push_str(&format!("show_volume={}\n", self.show_volume));
        out.push_str(&format!("show_order_book={}\n", self.show_order_book));
        out.push_str(&format!(
            "confirm_before_action={}\n",
            self.confirm_before_action
        ));
        out.push_str(&format!(
            "notifications_enabled={}\n",
            self.notifications_enabled
        ));
        out.push_str(&format!("sound_enabled={}\n", self.sound_enabled));
        out.push_str(&format!(
            "price_decimal_places={}\n",
            self.price_decimal_places
        ));
        out.push_str(&format!("default_symbol={}\n", self.default_symbol));
        out.push_str(&format!("watchlist={}\n", self.watchlist.join(",")));
        out.push_str(&format!("testnet_only={}\n", self.testnet_only));
        out.push_str(&format!("rest_base_url={}\n", self.rest_base_url));
        out
    }

    /// Parses `key=value` configuration text into validated settings.
    ///
    /// Empty input yields the defaults. Blank lines and lines starting with
    /// `#` are ignored, unknown keys and malformed values are collected as
    /// parse errors, and a repeated key keeps its last value. Symbols are
    /// normalized to uppercase. After parsing, the result must pass
    /// [`GuiSettings::validate`]; in particular a non-testnet endpoint or
    /// `testnet_only=false` is rejected.
    pub fn from_config_str(input: &str) -> Result<Self, Vec<ValidationError>> {
        let mut settings = Self::default();
        let mut errors: Vec<ValidationError> = Vec::new();

        for (index, raw_line) in input.lines().enumerate() {
            let line_number = index.checked_add(1).unwrap_or(usize::MAX);
            let line = raw_line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let (key, value) = match line.split_once('=') {
                Some((key, value)) => (key.trim(), value.trim()),
                None => {
                    errors.push(ValidationError::ParseError {
                        line: line_number,
                        message: "expected key=value".to_string(),
                    });
                    continue;
                }
            };
            match key {
                "theme" => match Theme::from_name(value) {
                    Some(theme) => settings.theme = theme,
                    None => errors.push(config_parse_error(line_number, key)),
                },
                "density" => match Density::from_name(value) {
                    Some(density) => settings.density = density,
                    None => errors.push(config_parse_error(line_number, key)),
                },
                "timeframe" => match ChartTimeframe::from_name(value) {
                    Some(timeframe) => settings.timeframe = timeframe,
                    None => errors.push(config_parse_error(line_number, key)),
                },
                "refresh_interval_ms" => match value.parse::<u32>() {
                    Ok(parsed) => settings.refresh_interval_ms = parsed,
                    Err(_) => errors.push(config_parse_error(line_number, key)),
                },
                "font_scale" => match value.parse::<f32>() {
                    Ok(parsed) => settings.font_scale = parsed,
                    Err(_) => errors.push(config_parse_error(line_number, key)),
                },
                "window_width" => match value.parse::<u32>() {
                    Ok(parsed) => settings.window_width = parsed,
                    Err(_) => errors.push(config_parse_error(line_number, key)),
                },
                "window_height" => match value.parse::<u32>() {
                    Ok(parsed) => settings.window_height = parsed,
                    Err(_) => errors.push(config_parse_error(line_number, key)),
                },
                "show_grid" => match parse_bool_setting(value) {
                    Some(parsed) => settings.show_grid = parsed,
                    None => errors.push(config_parse_error(line_number, key)),
                },
                "show_volume" => match parse_bool_setting(value) {
                    Some(parsed) => settings.show_volume = parsed,
                    None => errors.push(config_parse_error(line_number, key)),
                },
                "show_order_book" => match parse_bool_setting(value) {
                    Some(parsed) => settings.show_order_book = parsed,
                    None => errors.push(config_parse_error(line_number, key)),
                },
                "confirm_before_action" => match parse_bool_setting(value) {
                    Some(parsed) => settings.confirm_before_action = parsed,
                    None => errors.push(config_parse_error(line_number, key)),
                },
                "notifications_enabled" => match parse_bool_setting(value) {
                    Some(parsed) => settings.notifications_enabled = parsed,
                    None => errors.push(config_parse_error(line_number, key)),
                },
                "sound_enabled" => match parse_bool_setting(value) {
                    Some(parsed) => settings.sound_enabled = parsed,
                    None => errors.push(config_parse_error(line_number, key)),
                },
                "price_decimal_places" => match value.parse::<u8>() {
                    Ok(parsed) => settings.price_decimal_places = parsed,
                    Err(_) => errors.push(config_parse_error(line_number, key)),
                },
                "default_symbol" => {
                    settings.default_symbol = value.to_ascii_uppercase();
                }
                "watchlist" => {
                    if value.is_empty() {
                        settings.watchlist = Vec::new();
                    } else {
                        settings.watchlist = value
                            .split(',')
                            .map(|symbol| symbol.trim().to_ascii_uppercase())
                            .collect();
                    }
                }
                "testnet_only" => match parse_bool_setting(value) {
                    Some(parsed) => settings.testnet_only = parsed,
                    None => errors.push(config_parse_error(line_number, key)),
                },
                "rest_base_url" => {
                    settings.rest_base_url = value.to_string();
                }
                _ => {
                    errors.push(ValidationError::ParseError {
                        line: line_number,
                        message: format!("unknown key {key}"),
                    });
                }
            }
        }

        if !errors.is_empty() {
            return Err(errors);
        }
        settings.validate()?;
        Ok(settings)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_settings_are_valid_and_testnet_only() {
        let settings = GuiSettings::default();
        assert!(settings.is_valid());
        assert!(settings.testnet_only);
        assert_eq!(settings.rest_base_url, TESTNET_REST_BASE_URL);
        assert!(is_testnet_endpoint(TESTNET_REST_BASE_URL));
        assert!(is_testnet_endpoint("https://testnet.binance.vision/"));
        assert!(!is_testnet_endpoint("https://example.invalid"));
        assert!(!is_testnet_endpoint(""));
    }

    #[test]
    fn validation_collects_multiple_errors() {
        let mut settings = GuiSettings::default();
        settings.refresh_interval_ms = 0;
        settings.font_scale = f32::NAN;
        settings.window_width = 10;
        settings.price_decimal_places = 99;
        settings.default_symbol = "btc".to_string();
        settings.watchlist = vec![
            "BTCUSDT".to_string(),
            "BTCUSDT".to_string(),
            "x".to_string(),
        ];
        settings.testnet_only = false;
        settings.rest_base_url = "https://example.invalid".to_string();
        settings.notifications_enabled = false;
        settings.sound_enabled = true;

        let errors = settings.validate().expect_err("settings must be invalid");
        assert!(errors.len() >= 9);
        assert!(errors
            .iter()
            .any(|e| matches!(e, ValidationError::TestnetOnlyRequired)));
        assert!(errors
            .iter()
            .any(|e| matches!(e, ValidationError::DuplicateSymbol { .. })));
        assert!(errors
            .iter()
            .any(|e| matches!(e, ValidationError::NonTestnetEndpoint { .. })));
        assert!(errors.iter().any(|e| matches!(
            e,
            ValidationError::SoundWithoutNotifications
        )));
        for error in &errors {
            assert!(!error.to_string().is_empty());
        }
    }

    #[test]
    fn normalized_repairs_symbols_numbers_and_safety_fields() {
        let mut settings = GuiSettings::default();
        settings.refresh_interval_ms = 0;
        settings.font_scale = f32::INFINITY;
        settings.window_width = 99_999;
        settings.default_symbol = "  ethusdt ".to_string();
        settings.watchlist = vec![
            " btcusdt".to_string(),
            "BTCUSDT".to_string(),
            "bad-symbol!".to_string(),
            "solusdt".to_string(),
        ];
        settings.notifications_enabled = false;
        settings.sound_enabled = true;
        settings.testnet_only = false;
        settings.rest_base_url = "https://example.invalid".to_string();

        let fixed = settings.normalized();
        assert!(fixed.is_valid());
        assert_eq!(fixed.refresh_interval_ms, MIN_REFRESH_INTERVAL_MS);
        assert!((fixed.font_scale - 1.0).abs() < f32::EPSILON);
        assert_eq!(fixed.window_width, MAX_WINDOW_WIDTH);
        assert_eq!(fixed.default_symbol, "ETHUSDT");
        assert_eq!(
            fixed.watchlist,
            vec!["BTCUSDT".to_string(), "SOLUSDT".to_string()]
        );
        assert!(!fixed.sound_enabled);
        assert!(fixed.testnet_only);
        assert_eq!(fixed.rest_base_url, TESTNET_REST_BASE_URL);
        // The original is untouched.
        assert!(!settings.testnet_only);
    }

    #[test]
    fn watchlist_add_remove_and_capacity() {
        let mut settings = GuiSettings::default();
        assert_eq!(settings.add_to_watchlist(" solusdt "), Ok(true));
        assert_eq!(settings.add_to_watchlist("SOLUSDT"), Ok(false));
        assert!(settings.contains_symbol("solusdt"));
        assert!(settings.add_to_watchlist("").is_err());
        assert!(settings.add_to_watchlist("ab").is_err());
        assert!(settings.remove_from_watchlist("SolUsdt"));
        assert!(!settings.remove_from_watchlist("SOLUSDT"));
        assert!(!settings.contains_symbol("SOLUSDT"));

        settings.watchlist = (0..MAX_WATCHLIST_SYMBOLS)
            .map(|index| format!("SYM{index}"))
            .collect();
        assert!(matches!(
            settings.add_to_watchlist("EXTRA1"),
            Err(ValidationError::WatchlistTooLarge { .. })
        ));
    }

    #[test]
    fn checked_setters_preserve_old_values_on_error() {
        let mut settings = GuiSettings::default();
        assert!(settings.set_refresh_interval_ms(500).is_ok());
        assert!(settings.set_refresh_interval_ms(0).is_err());
        assert_eq!(settings.refresh_interval_ms, 500);
        assert_eq!(settings.refreshes_per_minute(), Some(120));

        assert!(settings.set_font_scale(1.25).is_ok());
        assert!(settings.set_font_scale(f32::NAN).is_err());
        assert!((settings.font_scale - 1.25).abs() < f32::EPSILON);
        let scaled = settings
            .effective_font_size_px(16.0)
            .expect("finite base size must scale");
        assert!((scaled - 20.0).abs() < 0.001);
        assert_eq!(settings.effective_font_size_px(0.0), None);
        assert_eq!(settings.effective_font_size_px(f32::NAN), None);

        assert!(settings.set_window_size(1_920, 1_080).is_ok());
        assert!(settings.set_window_size(10, 1_080).is_err());
        assert_eq!(settings.window_width, 1_920);
        assert_eq!(settings.window_area_pixels(), Some(1_920 * 1_080));

        assert!(settings.set_default_symbol(" ethusdt ").is_ok());
        assert_eq!(settings.default_symbol, "ETHUSDT");
        assert!(settings.set_default_symbol("!").is_err());
        assert_eq!(settings.default_symbol, "ETHUSDT");
    }

    #[test]
    fn config_round_trip_preserves_settings() {
        let mut settings = GuiSettings::default();
        settings.theme = Theme::Light;
        settings.density = Density::Compact;
        settings.timeframe = ChartTimeframe::FifteenMinutes;
        settings.refresh_interval_ms = 2_500;
        settings.font_scale = 1.2;
        settings.show_grid = false;
        settings.price_decimal_places = 4;
        settings.default_symbol = "ETHUSDT".to_string();
        settings.watchlist = vec!["ETHUSDT".to_string(), "SOLUSDT".to_string()];

        let text = settings.to_config_string();
        let parsed = GuiSettings::from_config_str(&text).expect("round trip");
        assert_eq!(parsed.theme, Theme::Light);
        assert_eq!(parsed.density, Density::Compact);
        assert_eq!(parsed.timeframe, ChartTimeframe::FifteenMinutes);
        assert_eq!(parsed.refresh_interval_ms, 2_500);
        assert!((parsed.font_scale - 1.2).abs() < 0.001);
        assert!(!parsed.show_grid);
        assert_eq!(parsed.price_decimal_places, 4);
        assert_eq!(parsed.default_symbol, "ETHUSDT");
        assert_eq!(parsed.watchlist, settings.watchlist);
        assert!(parsed.is_valid());
    }

    #[test]
    fn config_parsing_handles_empty_comments_and_bad_input() {
        let defaults = GuiSettings::from_config_str("").expect("empty is default");
        assert_eq!(defaults, GuiSettings::default());

        let parsed = GuiSettings::from_config_str(
            "# comment\n\ntheme = system\nshow_volume = off\n\
             default_symbol = solusdt\nwatchlist = solusdt, btcusdt\n",
        )
        .expect("comments and spacing must parse");
        assert_eq!(parsed.theme, Theme::System);
        assert!(!parsed.show_volume);
        assert_eq!(parsed.default_symbol, "SOLUSDT");
        assert_eq!(parsed.watchlist.len(), 2);

        let errors = GuiSettings::from_config_str(
            "nonsense\nunknown_key=1\nrefresh_interval_ms=soon\n",
        )
        .expect_err("bad input must be rejected");
        assert_eq!(errors.len(), 3);
        assert!(errors
            .iter()
            .all(|e| matches!(e, ValidationError::ParseError { .. })));

        // Safety fields cannot be switched off through configuration.
        assert!(GuiSettings::from_config_str("testnet_only=false\n").is_err());
        assert!(GuiSettings::from_config_str(
            "rest_base_url=https://example.invalid\n"
        )
        .is_err());
        assert!(GuiSettings::from_config_str("refresh_interval_ms=0\n").is_err());
    }

    #[test]
    fn enum_and_symbol_helpers_handle_short_input() {
        for theme in Theme::all() {
            assert_eq!(Theme::from_name(theme.as_str()), Some(*theme));
        }
        for density in Density::all() {
            assert_eq!(Density::from_name(density.as_str()), Some(*density));
        }
        for timeframe in ChartTimeframe::all() {
            assert_eq!(
                ChartTimeframe::from_name(timeframe.as_str()),
                Some(*timeframe)
            );
            assert!(timeframe.seconds() > 0);
        }
        assert_eq!(Theme::from_name(""), None);
        assert_eq!(ChartTimeframe::from_name("2h"), None);
        assert_eq!(ChartTimeframe::OneHour.seconds(), 3_600);

        assert_eq!(normalize_symbol(""), None);
        assert_eq!(normalize_symbol("ab"), None);
        assert_eq!(normalize_symbol("btc usdt"), None);
        assert_eq!(
            normalize_symbol(" btcusdt "),
            Some("BTCUSDT".to_string())
        );
        assert!(validate_symbol("BTCUSDT").is_ok());
        assert!(validate_symbol("btcusdt").is_err());
        assert!(validate_symbol("").is_err());
        assert_eq!(parse_bool_setting(" YES "), Some(true));
        assert_eq!(parse_bool_setting("off"), Some(false));
        assert_eq!(parse_bool_setting("maybe"), None);
    }
}
