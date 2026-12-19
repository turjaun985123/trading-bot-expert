//! Klines request parameter builder and validator for Binance Spot testnet.
//!
//! Step 3 of Trading Bot Expert is fixed by owner gate to `BTCUSDT` on the
//! `15m` timeframe (MA crossover fast 9 / slow 21 is handled elsewhere).
//! This module is pure logic only: it builds and validates the parameters
//! for `GET /api/v3/klines` and renders the full testnet URL as a string.
//! It performs no network or file I/O, holds no API keys, and refuses to
//! produce or accept live Binance URLs. Only
//! `https://testnet.binance.vision` is ever emitted.

use std::fmt;

/// The only base URL this module will ever emit: Binance Spot testnet.
pub const TESTNET_BASE_URL: &str = "https://testnet.binance.vision";

/// Path of the klines endpoint on the testnet REST API.
pub const KLINES_PATH: &str = "/api/v3/klines";

/// Owner-gated Step 3 symbol.
pub const DEFAULT_SYMBOL: &str = "BTCUSDT";

/// Owner-gated Step 3 interval string.
pub const DEFAULT_INTERVAL: &str = "15m";

/// Default number of candles requested when no limit is given.
pub const DEFAULT_LIMIT: u32 = 500;

/// Smallest accepted `limit` value.
pub const MIN_LIMIT: u32 = 1;

/// Largest accepted `limit` value (Binance klines maximum).
pub const MAX_LIMIT: u32 = 1000;

/// Shortest accepted symbol length, in bytes after normalisation.
pub const MIN_SYMBOL_LEN: usize = 5;

/// Longest accepted symbol length, in bytes after normalisation.
pub const MAX_SYMBOL_LEN: usize = 20;

/// Duration of one `15m` candle in milliseconds.
pub const INTERVAL_15M_MS: u64 = 900_000;

/// Errors returned when a klines request fails validation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KlinesRequestError {
    /// The symbol was empty or only whitespace.
    EmptySymbol,
    /// The symbol was shorter than [`MIN_SYMBOL_LEN`].
    SymbolTooShort {
        /// Length of the normalised symbol.
        len: usize,
        /// Minimum accepted length.
        min: usize,
    },
    /// The symbol was longer than [`MAX_SYMBOL_LEN`].
    SymbolTooLong {
        /// Length of the normalised symbol.
        len: usize,
        /// Maximum accepted length.
        max: usize,
    },
    /// The symbol contained a character that is not ASCII alphanumeric.
    InvalidSymbolChar {
        /// The offending character.
        ch: char,
    },
    /// The interval string is not a recognised Binance interval.
    UnsupportedInterval {
        /// The interval string that was rejected.
        interval: String,
    },
    /// The interval is recognised but is not the Step 3 `15m` gate.
    IntervalNotStep3 {
        /// The interval string that was rejected.
        interval: String,
    },
    /// The limit fell outside `MIN_LIMIT..=MAX_LIMIT`.
    LimitOutOfRange {
        /// The limit that was rejected.
        limit: u32,
        /// Minimum accepted limit.
        min: u32,
        /// Maximum accepted limit.
        max: u32,
    },
    /// A timestamp was zero, which is treated as "unset" rather than epoch.
    ZeroTimestamp {
        /// Name of the offending field (`startTime` or `endTime`).
        field: &'static str,
    },
    /// `endTime` was earlier than `startTime`.
    EndBeforeStart {
        /// The supplied `startTime` in milliseconds.
        start_time_ms: u64,
        /// The supplied `endTime` in milliseconds.
        end_time_ms: u64,
    },
    /// A URL was not a testnet klines URL (live URLs land here too).
    NotTestnetKlinesUrl {
        /// The URL that was rejected.
        url: String,
    },
}

impl fmt::Display for KlinesRequestError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptySymbol => write!(f, "symbol must not be empty"),
            Self::SymbolTooShort { len, min } => {
                write!(f, "symbol length {len} is below minimum {min}")
            }
            Self::SymbolTooLong { len, max } => {
                write!(f, "symbol length {len} exceeds maximum {max}")
            }
            Self::InvalidSymbolChar { ch } => {
                write!(f, "symbol contains invalid character {ch:?}")
            }
            Self::UnsupportedInterval { interval } => {
                write!(f, "unsupported interval {interval:?}")
            }
            Self::IntervalNotStep3 { interval } => {
                write!(
                    f,
                    "interval {interval:?} is not the Step 3 gate {DEFAULT_INTERVAL:?}"
                )
            }
            Self::LimitOutOfRange { limit, min, max } => {
                write!(f, "limit {limit} is outside {min}..={max}")
            }
            Self::ZeroTimestamp { field } => {
                write!(f, "{field} must not be zero")
            }
            Self::EndBeforeStart {
                start_time_ms,
                end_time_ms,
            } => write!(
                f,
                "endTime {end_time_ms} is before startTime {start_time_ms}"
            ),
            Self::NotTestnetKlinesUrl { url } => {
                write!(f, "not a testnet klines URL: {url:?}")
            }
        }
    }
}

impl std::error::Error for KlinesRequestError {}

/// A recognised Binance klines interval.
///
/// Only [`KlinesInterval::FifteenMinutes`] passes Step 3 request
/// validation; the other variants exist so a wrong interval can be
/// reported precisely instead of as an unknown string.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum KlinesInterval {
    /// `1m`
    OneMinute,
    /// `3m`
    ThreeMinutes,
    /// `5m`
    FiveMinutes,
    /// `15m` — the owner-gated Step 3 interval.
    #[default]
    FifteenMinutes,
    /// `30m`
    ThirtyMinutes,
    /// `1h`
    OneHour,
    /// `4h`
    FourHours,
    /// `1d`
    OneDay,
}

impl KlinesInterval {
    /// Parses an interval string such as `"15m"`.
    pub fn parse(raw: &str) -> Result<Self, KlinesRequestError> {
        match raw.trim() {
            "1m" => Ok(Self::OneMinute),
            "3m" => Ok(Self::ThreeMinutes),
            "5m" => Ok(Self::FiveMinutes),
            "15m" => Ok(Self::FifteenMinutes),
            "30m" => Ok(Self::ThirtyMinutes),
            "1h" => Ok(Self::OneHour),
            "4h" => Ok(Self::FourHours),
            "1d" => Ok(Self::OneDay),
            other => Err(KlinesRequestError::UnsupportedInterval {
                interval: other.to_string(),
            }),
        }
    }

    /// The canonical Binance interval string, e.g. `"15m"`.
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::OneMinute => "1m",
            Self::ThreeMinutes => "3m",
            Self::FiveMinutes => "5m",
            Self::FifteenMinutes => "15m",
            Self::ThirtyMinutes => "30m",
            Self::OneHour => "1h",
            Self::FourHours => "4h",
            Self::OneDay => "1d",
        }
    }

    /// Duration of one candle of this interval in milliseconds.
    pub fn millis(&self) -> u64 {
        match self {
            Self::OneMinute => 60_000,
            Self::ThreeMinutes => 180_000,
            Self::FiveMinutes => 300_000,
            Self::FifteenMinutes => INTERVAL_15M_MS,
            Self::ThirtyMinutes => 1_800_000,
            Self::OneHour => 3_600_000,
            Self::FourHours => 14_400_000,
            Self::OneDay => 86_400_000,
        }
    }

    /// Whether this is the owner-gated Step 3 interval (`15m`).
    pub fn is_step3(&self) -> bool {
        matches!(self, Self::FifteenMinutes)
    }
}

impl fmt::Display for KlinesInterval {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Normalises and validates a symbol: trims whitespace, uppercases ASCII,
/// then requires `MIN_SYMBOL_LEN..=MAX_SYMBOL_LEN` ASCII alphanumeric
/// characters. Returns the normalised symbol.
pub fn validate_symbol(raw: &str) -> Result<String, KlinesRequestError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(KlinesRequestError::EmptySymbol);
    }
    let normalised: String = trimmed.chars().map(|ch| ch.to_ascii_uppercase()).collect();
    if normalised.len() < MIN_SYMBOL_LEN {
        return Err(KlinesRequestError::SymbolTooShort {
            len: normalised.len(),
            min: MIN_SYMBOL_LEN,
        });
    }
    if normalised.len() > MAX_SYMBOL_LEN {
        return Err(KlinesRequestError::SymbolTooLong {
            len: normalised.len(),
            max: MAX_SYMBOL_LEN,
        });
    }
    for ch in normalised.chars() {
        if !ch.is_ascii_alphanumeric() {
            return Err(KlinesRequestError::InvalidSymbolChar { ch });
        }
    }
    Ok(normalised)
}

/// Validates a `limit` value against `MIN_LIMIT..=MAX_LIMIT`.
pub fn validate_limit(limit: u32) -> Result<u32, KlinesRequestError> {
    if !(MIN_LIMIT..=MAX_LIMIT).contains(&limit) {
        return Err(KlinesRequestError::LimitOutOfRange {
            limit,
            min: MIN_LIMIT,
            max: MAX_LIMIT,
        });
    }
    Ok(limit)
}

/// Validates an optional `startTime`/`endTime` pair (milliseconds).
///
/// Zero is rejected as "unset"; when both are present, `endTime` must not
/// be earlier than `startTime` (equal is allowed and means one candle).
pub fn validate_time_range(
    start_time_ms: Option<u64>,
    end_time_ms: Option<u64>,
) -> Result<(), KlinesRequestError> {
    if start_time_ms == Some(0) {
        return Err(KlinesRequestError::ZeroTimestamp { field: "startTime" });
    }
    if end_time_ms == Some(0) {
        return Err(KlinesRequestError::ZeroTimestamp { field: "endTime" });
    }
    if let (Some(start), Some(end)) = (start_time_ms, end_time_ms) {
        if end < start {
            return Err(KlinesRequestError::EndBeforeStart {
                start_time_ms: start,
                end_time_ms: end,
            });
        }
    }
    Ok(())
}

/// Percent-encodes a query-string value, leaving unreserved characters
/// (`A-Z a-z 0-9 - _ . ~`) untouched.
pub fn percent_encode_query_value(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for byte in raw.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char);
            }
            _ => {
                out.push_str(&format!("%{byte:02X}"));
            }
        }
    }
    out
}

/// Whether `url` is exactly a testnet klines URL produced by this module:
/// it must start with the testnet base plus klines path and a query string.
/// Any non-testnet host never satisfies this check.
pub fn is_testnet_klines_url(url: &str) -> bool {
    let prefix = format!("{TESTNET_BASE_URL}{KLINES_PATH}?");
    url.starts_with(&prefix) && url.len() > prefix.len()
}

/// Validates that `url` is a testnet klines URL, refusing anything else.
pub fn validate_testnet_klines_url(url: &str) -> Result<(), KlinesRequestError> {
    if is_testnet_klines_url(url) {
        Ok(())
    } else {
        Err(KlinesRequestError::NotTestnetKlinesUrl {
            url: url.to_string(),
        })
    }
}

/// A validated klines request for the Binance Spot testnet.
///
/// Construct via [`KlinesRequest::new`], [`KlinesRequest::default_step3`],
/// or [`KlinesRequestBuilder`]. Fields are public for inspection; mutate
/// through the `try_with_*` helpers to keep validation intact.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KlinesRequest {
    /// Normalised symbol, e.g. `BTCUSDT`.
    pub symbol: String,
    /// Candle interval; always `15m` after Step 3 validation.
    pub interval: KlinesInterval,
    /// Maximum number of candles to return, `1..=1000`.
    pub limit: u32,
    /// Optional inclusive `startTime` in milliseconds.
    pub start_time_ms: Option<u64>,
    /// Optional inclusive `endTime` in milliseconds.
    pub end_time_ms: Option<u64>,
}

impl KlinesRequest {
    /// Builds and validates a request. The interval must be `15m`.
    pub fn new(
        symbol: &str,
        interval: KlinesInterval,
        limit: u32,
        start_time_ms: Option<u64>,
        end_time_ms: Option<u64>,
    ) -> Result<Self, KlinesRequestError> {
        let symbol = validate_symbol(symbol)?;
        if !interval.is_step3() {
            return Err(KlinesRequestError::IntervalNotStep3 {
                interval: interval.as_str().to_string(),
            });
        }
        let limit = validate_limit(limit)?;
        validate_time_range(start_time_ms, end_time_ms)?;
        Ok(Self {
            symbol,
            interval,
            limit,
            start_time_ms,
            end_time_ms,
        })
    }

    /// The owner-gated Step 3 request: `BTCUSDT`, `15m`, default limit,
    /// no time bounds (most recent candles).
    pub fn default_step3() -> Self {
        Self {
            symbol: DEFAULT_SYMBOL.to_string(),
            interval: KlinesInterval::FifteenMinutes,
            limit: DEFAULT_LIMIT,
            start_time_ms: None,
            end_time_ms: None,
        }
    }

    /// Starts a builder pre-filled with the Step 3 defaults.
    pub fn builder() -> KlinesRequestBuilder {
        KlinesRequestBuilder::new()
    }

    /// Re-validates the current field values, e.g. after direct mutation.
    pub fn validate(&self) -> Result<(), KlinesRequestError> {
        validate_symbol(&self.symbol)?;
        if !self.interval.is_step3() {
            return Err(KlinesRequestError::IntervalNotStep3 {
                interval: self.interval.as_str().to_string(),
            });
        }
        validate_limit(self.limit)?;
        validate_time_range(self.start_time_ms, self.end_time_ms)
    }

    /// Returns a copy with a new validated symbol.
    pub fn try_with_symbol(&self, symbol: &str) -> Result<Self, KlinesRequestError> {
        let mut next = self.clone();
        next.symbol = validate_symbol(symbol)?;
        Ok(next)
    }

    /// Returns a copy with a new validated limit.
    pub fn try_with_limit(&self, limit: u32) -> Result<Self, KlinesRequestError> {
        let mut next = self.clone();
        next.limit = validate_limit(limit)?;
        Ok(next)
    }

    /// Returns a copy with a new validated `startTime`/`endTime` pair.
    pub fn try_with_time_range(
        &self,
        start_time_ms: Option<u64>,
        end_time_ms: Option<u64>,
    ) -> Result<Self, KlinesRequestError> {
        validate_time_range(start_time_ms, end_time_ms)?;
        let mut next = self.clone();
        next.start_time_ms = start_time_ms;
        next.end_time_ms = end_time_ms;
        Ok(next)
    }

    /// Whether this request matches the Step 3 gate exactly:
    /// `BTCUSDT` on `15m` (limit and time bounds may vary).
    pub fn is_step3_gate(&self) -> bool {
        self.symbol == DEFAULT_SYMBOL && self.interval.is_step3()
    }

    /// Renders the query string in stable order:
    /// `symbol`, `interval`, `limit`, then `startTime` and `endTime`
    /// when present.
    pub fn query_string(&self) -> String {
        let mut query = format!(
            "symbol={}&interval={}&limit={}",
            percent_encode_query_value(&self.symbol),
            self.interval.as_str(),
            self.limit
        );
        if let Some(start) = self.start_time_ms {
            query.push_str(&format!("&startTime={start}"));
        }
        if let Some(end) = self.end_time_ms {
            query.push_str(&format!("&endTime={end}"));
        }
        query
    }

    /// Renders the full testnet URL. This is the only URL form this
    /// module produces; live Binance hosts are never emitted.
    pub fn url(&self) -> String {
        format!("{TESTNET_BASE_URL}{KLINES_PATH}?{}", self.query_string())
    }

    /// Span covered by `limit` candles of this interval, in milliseconds,
    /// using saturating arithmetic.
    pub fn limit_span_ms(&self) -> u64 {
        u64::from(self.limit).saturating_mul(self.interval.millis())
    }

    /// Number of candles needed to cover the explicit time range, or
    /// `None` when either bound is missing or the range needs more than
    /// [`MAX_LIMIT`] candles.
    pub fn required_limit_for_range(&self) -> Option<u32> {
        let start = self.start_time_ms?;
        let end = self.end_time_ms?;
        let span = end.checked_sub(start)?;
        let candles = span / self.interval.millis() + 1;
        if candles > u64::from(MAX_LIMIT) {
            None
        } else {
            u32::try_from(candles).ok()
        }
    }

    /// Whether `limit` is large enough to return the whole explicit
    /// time range. `true` when no explicit range is set.
    pub fn range_fully_covered_by_limit(&self) -> bool {
        match self.required_limit_for_range() {
            Some(required) => self.limit >= required,
            None => self.start_time_ms.is_none() || self.end_time_ms.is_none(),
        }
    }

    /// Expected number of candles in the response: the smaller of the
    /// limit and the candles in the explicit range, or just the limit
    /// when no explicit range is set.
    pub fn expected_candle_count(&self) -> u32 {
        match self.required_limit_for_range() {
            Some(required) => self.limit.min(required),
            None => self.limit,
        }
    }
}

impl Default for KlinesRequest {
    fn default() -> Self {
        Self::default_step3()
    }
}

/// Builder for [`KlinesRequest`], pre-filled with the Step 3 defaults
/// (`BTCUSDT`, `15m`, [`DEFAULT_LIMIT`], no time bounds).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KlinesRequestBuilder {
    /// Symbol as supplied; normalised and validated in `build`.
    pub symbol: String,
    /// Interval; must be `15m` to pass `build`.
    pub interval: KlinesInterval,
    /// Requested limit; validated in `build`.
    pub limit: u32,
    /// Optional inclusive `startTime` in milliseconds.
    pub start_time_ms: Option<u64>,
    /// Optional inclusive `endTime` in milliseconds.
    pub end_time_ms: Option<u64>,
}

impl KlinesRequestBuilder {
    /// Creates a builder with the Step 3 defaults.
    pub fn new() -> Self {
        Self {
            symbol: DEFAULT_SYMBOL.to_string(),
            interval: KlinesInterval::FifteenMinutes,
            limit: DEFAULT_LIMIT,
            start_time_ms: None,
            end_time_ms: None,
        }
    }

    /// Sets the symbol (normalised and validated in `build`).
    pub fn symbol(mut self, symbol: &str) -> Self {
        self.symbol = symbol.to_string();
        self
    }

    /// Sets the interval from a parsed value.
    pub fn interval(mut self, interval: KlinesInterval) -> Self {
        self.interval = interval;
        self
    }

    /// Sets the interval from a string such as `"15m"`.
    pub fn interval_str(self, raw: &str) -> Result<Self, KlinesRequestError> {
        Ok(self.interval(KlinesInterval::parse(raw)?))
    }

    /// Sets the limit (validated in `build`).
    pub fn limit(mut self, limit: u32) -> Self {
        self.limit = limit;
        self
    }

    /// Sets the inclusive `startTime` in milliseconds.
    pub fn start_time_ms(mut self, start_time_ms: u64) -> Self {
        self.start_time_ms = Some(start_time_ms);
        self
    }

    /// Sets the inclusive `endTime` in milliseconds.
    pub fn end_time_ms(mut self, end_time_ms: u64) -> Self {
        self.end_time_ms = Some(end_time_ms);
        self
    }

    /// Sets both time bounds at once.
    pub fn time_range(mut self, start_time_ms: u64, end_time_ms: u64) -> Self {
        self.start_time_ms = Some(start_time_ms);
        self.end_time_ms = Some(end_time_ms);
        self
    }

    /// Clears both time bounds, requesting the most recent candles.
    pub fn clear_time_range(mut self) -> Self {
        self.start_time_ms = None;
        self.end_time_ms = None;
        self
    }

    /// Validates everything and produces the request.
    pub fn build(&self) -> Result<KlinesRequest, KlinesRequestError> {
        KlinesRequest::new(
            &self.symbol,
            self.interval,
            self.limit,
            self.start_time_ms,
            self.end_time_ms,
        )
    }
}

impl Default for KlinesRequestBuilder {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_step3_url_is_testnet_btcusdt_15m() {
        let request = KlinesRequest::default_step3();
        assert!(request.is_step3_gate());
        assert_eq!(
            request.url(),
            "https://testnet.binance.vision/api/v3/klines?symbol=BTCUSDT&interval=15m&limit=500"
        );
        assert!(is_testnet_klines_url(&request.url()));
        assert_eq!(validate_testnet_klines_url(&request.url()), Ok(()));
    }

    #[test]
    fn builder_renders_time_range_in_stable_order() {
        let request = KlinesRequest::builder()
            .symbol(" btcusdt ")
            .limit(100)
            .time_range(1_700_000_000_000, 1_700_005_400_000)
            .build()
            .expect("valid request");
        assert_eq!(request.symbol, "BTCUSDT");
        assert_eq!(
            request.query_string(),
            "symbol=BTCUSDT&interval=15m&limit=100\
             &startTime=1700000000000&endTime=1700005400000"
        );
        // 5_400_000 ms is exactly six 15m candles, plus the inclusive start.
        assert_eq!(request.required_limit_for_range(), Some(7));
        assert!(request.range_fully_covered_by_limit());
        assert_eq!(request.expected_candle_count(), 7);
    }

    #[test]
    fn non_15m_interval_is_refused_for_step3() {
        let err = KlinesRequest::builder()
            .interval_str("1h")
            .expect("1h parses")
            .build()
            .expect_err("1h must be refused");
        assert_eq!(
            err,
            KlinesRequestError::IntervalNotStep3 {
                interval: "1h".to_string()
            }
        );
        assert_eq!(
            KlinesInterval::parse("7m"),
            Err(KlinesRequestError::UnsupportedInterval {
                interval: "7m".to_string()
            })
        );
        assert_eq!(
            KlinesInterval::parse("15m"),
            Ok(KlinesInterval::FifteenMinutes)
        );
        assert_eq!(KlinesInterval::FifteenMinutes.millis(), INTERVAL_15M_MS);
    }

    #[test]
    fn invalid_symbols_are_rejected_without_panicking() {
        assert_eq!(validate_symbol(""), Err(KlinesRequestError::EmptySymbol));
        assert_eq!(validate_symbol("   "), Err(KlinesRequestError::EmptySymbol));
        assert_eq!(
            validate_symbol("BTC"),
            Err(KlinesRequestError::SymbolTooShort { len: 3, min: 5 })
        );
        assert_eq!(
            validate_symbol("BTC-USDT"),
            Err(KlinesRequestError::InvalidSymbolChar { ch: '-' })
        );
        assert!(matches!(
            validate_symbol("ABCDEFGHIJKLMNOPQRSTU"),
            Err(KlinesRequestError::SymbolTooLong { .. })
        ));
        assert_eq!(validate_symbol("ethusdt"), Ok("ETHUSDT".to_string()));
    }

    #[test]
    fn limit_bounds_are_enforced() {
        assert_eq!(validate_limit(1), Ok(1));
        assert_eq!(validate_limit(1000), Ok(1000));
        assert!(matches!(
            validate_limit(0),
            Err(KlinesRequestError::LimitOutOfRange { limit: 0, .. })
        ));
        assert!(matches!(
            KlinesRequest::builder().limit(1001).build(),
            Err(KlinesRequestError::LimitOutOfRange { limit: 1001, .. })
        ));
        let request = KlinesRequest::default_step3()
            .try_with_limit(21)
            .expect("21 is in range");
        assert_eq!(request.limit_span_ms(), 21 * INTERVAL_15M_MS);
        assert_eq!(request.expected_candle_count(), 21);
    }

    #[test]
    fn bad_time_ranges_are_rejected() {
        assert_eq!(
            validate_time_range(Some(0), None),
            Err(KlinesRequestError::ZeroTimestamp { field: "startTime" })
        );
        assert_eq!(
            validate_time_range(None, Some(0)),
            Err(KlinesRequestError::ZeroTimestamp { field: "endTime" })
        );
        assert_eq!(
            validate_time_range(Some(2_000), Some(1_000)),
            Err(KlinesRequestError::EndBeforeStart {
                start_time_ms: 2_000,
                end_time_ms: 1_000
            })
        );
        assert_eq!(validate_time_range(Some(1_000), Some(1_000)), Ok(()));
        assert_eq!(validate_time_range(None, None), Ok(()));
    }

    #[test]
    fn non_testnet_urls_are_refused() {
        let live = "https://example.invalid/api/v3/klines?symbol=BTCUSDT&interval=15m";
        assert!(!is_testnet_klines_url(live));
        assert!(matches!(
            validate_testnet_klines_url(live),
            Err(KlinesRequestError::NotTestnetKlinesUrl { .. })
        ));
        assert!(!is_testnet_klines_url(
            "https://testnet.binance.vision/api/v3/klines"
        ));
        assert!(!is_testnet_klines_url(""));
    }

    #[test]
    fn oversized_range_reports_uncovered_and_caps_expectation() {
        let start = 1_700_000_000_000_u64;
        let end = start + INTERVAL_15M_MS * 2_000;
        let request = KlinesRequest::builder()
            .limit(1000)
            .time_range(start, end)
            .build()
            .expect("range itself is valid");
        assert_eq!(request.required_limit_for_range(), None);
        assert!(!request.range_fully_covered_by_limit());
        assert_eq!(request.expected_candle_count(), 1000);
        assert_eq!(percent_encode_query_value("BTC USDT&x"), "BTC%20USDT%26x");
    }
}
