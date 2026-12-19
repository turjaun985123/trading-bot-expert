//! Trading symbol parsing and validation.
//!
//! A trading symbol names a pair of assets: a base asset that is bought or
//! sold, and a quote asset that prices it. Binance Spot writes pairs without
//! a separator, for example `BTCUSDT` (base `BTC`, quote `USDT`), while
//! humans often write `BTC/USDT`, `BTC-USDT`, or `btc_usdt`.
//!
//! This module is market-agnostic and standalone: it only parses and
//! validates symbol strings. It performs no network access and knows nothing
//! about any exchange account. Splitting a concatenated symbol relies on a
//! list of well-known quote assets, matched longest-first so that, for
//! example, `BTCFDUSD` splits as `BTC`/`FDUSD` rather than `BTCFD`/`USD`.
//! Symbols whose quote asset is not in that list can still be constructed
//! explicitly with [`TradingSymbol::new`] or parsed with a separator.

use std::fmt;
use std::str::FromStr;

/// Minimum length of a base or quote asset code.
pub const MIN_ASSET_LEN: usize = 2;
/// Maximum length of a base or quote asset code.
pub const MAX_ASSET_LEN: usize = 12;
/// Maximum length of a canonical concatenated symbol such as `BTCUSDT`.
pub const MAX_SYMBOL_LEN: usize = 20;

/// Quote assets recognised when splitting a concatenated symbol.
///
/// Ordered longest-first within each length so suffix matching is
/// unambiguous. This is a parsing aid, not a claim that every combination
/// is listed or tradable on any venue.
pub const KNOWN_QUOTES: &[&str] = &[
    "FDUSD", "USDT", "USDC", "BUSD", "TUSD", "USDP", "DAI", "USD", "EUR", "GBP", "JPY", "AUD",
    "TRY", "BRL", "BTC", "ETH", "BNB", "SOL", "XRP", "DOGE",
];

/// Separators accepted between base and quote assets.
pub const SEPARATORS: &[char] = &['/', '-', '_', ':'];

/// Error returned when a trading symbol cannot be parsed or validated.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum SymbolError {
    /// The input was empty or only whitespace.
    Empty,
    /// The canonical symbol was longer than [`MAX_SYMBOL_LEN`].
    TooLong {
        /// Length of the offending symbol.
        len: usize,
    },
    /// The input contained a character that is not ASCII alphanumeric
    /// or an accepted separator.
    InvalidCharacter(char),
    /// The input contained more than one separator, or a separator with
    /// an empty side.
    MalformedSeparator,
    /// No known quote asset was found as a suffix of the symbol.
    UnknownQuote,
    /// The base asset code was invalid.
    InvalidBase(String),
    /// The quote asset code was invalid.
    InvalidQuote(String),
    /// Base and quote assets were identical.
    SameBaseAndQuote(String),
}

impl fmt::Display for SymbolError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SymbolError::Empty => write!(f, "symbol is empty"),
            SymbolError::TooLong { len } => {
                write!(f, "symbol length {len} exceeds maximum {MAX_SYMBOL_LEN}")
            }
            SymbolError::InvalidCharacter(c) => {
                write!(f, "symbol contains invalid character {c:?}")
            }
            SymbolError::MalformedSeparator => write!(f, "symbol separator is malformed"),
            SymbolError::UnknownQuote => {
                write!(f, "symbol has no recognised quote asset suffix")
            }
            SymbolError::InvalidBase(base) => write!(f, "invalid base asset {base:?}"),
            SymbolError::InvalidQuote(quote) => write!(f, "invalid quote asset {quote:?}"),
            SymbolError::SameBaseAndQuote(asset) => {
                write!(f, "base and quote asset are both {asset:?}")
            }
        }
    }
}

impl std::error::Error for SymbolError {}

/// A validated trading pair, stored in canonical uppercase form.
///
/// `base` is the asset being traded and `quote` is the asset it is priced
/// in, so `BTCUSDT` has base `BTC` and quote `USDT`. The fields are public
/// for convenient access; prefer [`TradingSymbol::new`] or
/// [`TradingSymbol::parse`] over direct construction so the values are
/// validated and normalised.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TradingSymbol {
    /// Base asset code, uppercase, for example `BTC`.
    pub base: String,
    /// Quote asset code, uppercase, for example `USDT`.
    pub quote: String,
}

impl TradingSymbol {
    /// Creates a symbol from separate base and quote asset codes.
    ///
    /// Inputs are trimmed and uppercased. Each code must be
    /// [`MIN_ASSET_LEN`] to [`MAX_ASSET_LEN`] ASCII alphanumeric characters,
    /// contain at least one letter, and differ from the other code. Unlike
    /// [`TradingSymbol::parse`], the quote need not be a known quote asset.
    pub fn new(base: &str, quote: &str) -> Result<Self, SymbolError> {
        let base = normalize_asset(base)
            .ok_or_else(|| SymbolError::InvalidBase(base.trim().to_ascii_uppercase()))?;
        let quote = normalize_asset(quote)
            .ok_or_else(|| SymbolError::InvalidQuote(quote.trim().to_ascii_uppercase()))?;
        if base == quote {
            return Err(SymbolError::SameBaseAndQuote(base));
        }
        let len = base.len().saturating_add(quote.len());
        if len > MAX_SYMBOL_LEN {
            return Err(SymbolError::TooLong { len });
        }
        Ok(Self { base, quote })
    }

    /// Parses a symbol in concatenated or separated form.
    ///
    /// Accepts inputs such as `BTCUSDT`, `btcusdt`, `BTC/USDT`, `BTC-USDT`,
    /// `BTC_USDT`, and `BTC:USDT`, with surrounding whitespace ignored.
    /// Concatenated forms are split by matching the longest known quote
    /// asset from [`KNOWN_QUOTES`] as a suffix; separated forms may use any
    /// valid quote asset. Empty, malformed, or over-long inputs return an
    /// error rather than panicking.
    pub fn parse(input: &str) -> Result<Self, SymbolError> {
        let trimmed = input.trim();
        if trimmed.is_empty() {
            return Err(SymbolError::Empty);
        }
        for c in trimmed.chars() {
            if !c.is_ascii_alphanumeric() && !SEPARATORS.contains(&c) {
                return Err(SymbolError::InvalidCharacter(c));
            }
        }
        let upper = trimmed.to_ascii_uppercase();
        let separator_count = upper.chars().filter(|c| SEPARATORS.contains(c)).count();
        if separator_count > 1 {
            return Err(SymbolError::MalformedSeparator);
        }
        if separator_count == 1 {
            let mut parts = upper.split(|c| SEPARATORS.contains(&c));
            let base = parts.next().unwrap_or_default();
            let quote = parts.next().unwrap_or_default();
            if base.is_empty() || quote.is_empty() {
                return Err(SymbolError::MalformedSeparator);
            }
            return Self::new(base, quote);
        }
        if upper.len() > MAX_SYMBOL_LEN {
            return Err(SymbolError::TooLong { len: upper.len() });
        }
        for quote in KNOWN_QUOTES {
            let base = upper
                .strip_suffix(quote)
                .filter(|base| base.len() >= MIN_ASSET_LEN);
            if let Some(base) = base {
                return Self::new(base, quote);
            }
        }
        Err(SymbolError::UnknownQuote)
    }

    /// Returns the canonical concatenated form, for example `BTCUSDT`.
    pub fn canonical(&self) -> String {
        let mut out = String::with_capacity(self.base.len() + self.quote.len());
        out.push_str(&self.base);
        out.push_str(&self.quote);
        out
    }

    /// Returns the symbol joined by `separator`, for example `BTC/USDT`.
    pub fn with_separator(&self, separator: char) -> String {
        format!("{}{}{}", self.base, separator, self.quote)
    }

    /// Returns `true` if the quote asset is a common stablecoin.
    pub fn is_stable_quoted(&self) -> bool {
        matches!(
            self.quote.as_str(),
            "USDT" | "USDC" | "BUSD" | "FDUSD" | "TUSD" | "USDP" | "DAI"
        )
    }

    /// Returns `true` if the quote asset is a common fiat currency code.
    pub fn is_fiat_quoted(&self) -> bool {
        matches!(
            self.quote.as_str(),
            "USD" | "EUR" | "GBP" | "JPY" | "AUD" | "TRY" | "BRL"
        )
    }

    /// Returns the inverse pair with base and quote swapped.
    ///
    /// This is a purely textual operation; it does not imply the inverse
    /// pair is listed anywhere. It cannot fail for a symbol that was
    /// validated on construction, but direct field construction could
    /// produce values that fail validation, hence the `Result`.
    pub fn inverted(&self) -> Result<Self, SymbolError> {
        Self::new(&self.quote, &self.base)
    }

    /// Returns `true` if `asset` (case-insensitive) is either side of
    /// this pair.
    pub fn involves(&self, asset: &str) -> bool {
        let asset = asset.trim();
        self.base.eq_ignore_ascii_case(asset) || self.quote.eq_ignore_ascii_case(asset)
    }
}

impl fmt::Display for TradingSymbol {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}{}", self.base, self.quote)
    }
}

impl FromStr for TradingSymbol {
    type Err = SymbolError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::parse(s)
    }
}

/// Normalises and validates a single asset code.
///
/// Returns the trimmed, uppercased code, or `None` if it is outside the
/// length bounds, contains non-alphanumeric characters, or has no letter
/// (so purely numeric codes such as `123` are rejected, while codes such
/// as `1INCH` are accepted).
pub fn normalize_asset(input: &str) -> Option<String> {
    let trimmed = input.trim();
    if trimmed.len() < MIN_ASSET_LEN || trimmed.len() > MAX_ASSET_LEN {
        return None;
    }
    if !trimmed.chars().all(|c| c.is_ascii_alphanumeric()) {
        return None;
    }
    if !trimmed.chars().any(|c| c.is_ascii_alphabetic()) {
        return None;
    }
    Some(trimmed.to_ascii_uppercase())
}

/// Returns `true` if `input` parses as a valid trading symbol.
pub fn is_valid_symbol(input: &str) -> bool {
    TradingSymbol::parse(input).is_ok()
}

/// Splits a symbol into its `(base, quote)` asset codes.
///
/// This is a convenience wrapper over [`TradingSymbol::parse`] for callers
/// that only need the two codes.
pub fn split_symbol(input: &str) -> Result<(String, String), SymbolError> {
    let symbol = TradingSymbol::parse(input)?;
    Ok((symbol.base, symbol.quote))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_concatenated_symbol() {
        let symbol = TradingSymbol::parse("BTCUSDT").expect("valid symbol");
        assert_eq!(symbol.base, "BTC");
        assert_eq!(symbol.quote, "USDT");
        assert_eq!(symbol.canonical(), "BTCUSDT");
        assert_eq!(symbol.to_string(), "BTCUSDT");
        assert!(symbol.is_stable_quoted());
        assert!(!symbol.is_fiat_quoted());
    }

    #[test]
    fn parses_separated_and_lowercase_forms() {
        for input in ["BTC/USDT", "btc-usdt", " Btc_Usdt ", "BTC:USDT"] {
            let symbol = TradingSymbol::parse(input).expect("valid symbol");
            assert_eq!(symbol.base, "BTC", "input {input:?}");
            assert_eq!(symbol.quote, "USDT", "input {input:?}");
            assert_eq!(symbol.with_separator('/'), "BTC/USDT");
        }
        let parsed: TradingSymbol = "ethbtc".parse().expect("valid symbol");
        assert_eq!(parsed.base, "ETH");
        assert_eq!(parsed.quote, "BTC");
    }

    #[test]
    fn longest_known_quote_wins() {
        let symbol = TradingSymbol::parse("BTCFDUSD").expect("valid symbol");
        assert_eq!(symbol.base, "BTC");
        assert_eq!(symbol.quote, "FDUSD");

        let numeric_base = TradingSymbol::parse("1INCHUSDT").expect("valid symbol");
        assert_eq!(numeric_base.base, "1INCH");
        assert_eq!(numeric_base.quote, "USDT");
    }

    #[test]
    fn rejects_invalid_inputs_without_panicking() {
        assert_eq!(TradingSymbol::parse(""), Err(SymbolError::Empty));
        assert_eq!(TradingSymbol::parse("   "), Err(SymbolError::Empty));
        assert_eq!(
            TradingSymbol::parse("BTC USDT"),
            Err(SymbolError::InvalidCharacter(' '))
        );
        assert_eq!(
            TradingSymbol::parse("BTC/USDT/ETH"),
            Err(SymbolError::MalformedSeparator)
        );
        assert_eq!(
            TradingSymbol::parse("/USDT"),
            Err(SymbolError::MalformedSeparator)
        );
        assert_eq!(
            TradingSymbol::parse("BTCXYZQ"),
            Err(SymbolError::UnknownQuote)
        );
        assert!(TradingSymbol::parse("A").is_err());
        assert!(TradingSymbol::parse(&"A".repeat(64)).is_err());
        assert!(!is_valid_symbol("not a symbol!"));
        assert!(is_valid_symbol("SOLUSDT"));
    }

    #[test]
    fn new_validates_assets_and_helpers_work() {
        let symbol = TradingSymbol::new("btc", "eur").expect("valid symbol");
        assert_eq!(symbol.canonical(), "BTCEUR");
        assert!(symbol.is_fiat_quoted());
        assert!(symbol.involves("BTC"));
        assert!(symbol.involves("eur"));
        assert!(!symbol.involves("ETH"));

        let inverted = symbol.inverted().expect("inverse is valid");
        assert_eq!(inverted.base, "EUR");
        assert_eq!(inverted.quote, "BTC");

        assert!(matches!(
            TradingSymbol::new("BTC", "btc"),
            Err(SymbolError::SameBaseAndQuote(_))
        ));
        assert!(matches!(
            TradingSymbol::new("123", "USDT"),
            Err(SymbolError::InvalidBase(_))
        ));
        assert!(matches!(
            TradingSymbol::new("BTC", "U"),
            Err(SymbolError::InvalidQuote(_))
        ));

        let (base, quote) = split_symbol("ETHUSDT").expect("valid symbol");
        assert_eq!((base.as_str(), quote.as_str()), ("ETH", "USDT"));
        assert_eq!(normalize_asset(" btc "), Some("BTC".to_string()));
        assert_eq!(normalize_asset(""), None);
    }
}
