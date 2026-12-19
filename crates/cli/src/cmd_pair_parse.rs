//! Parsing for trading-pair command-line arguments such as `BTC/USDT`.
//!
//! The parser is deliberately market-agnostic: it knows nothing about any
//! exchange, makes no network calls, and needs no credentials. It accepts
//! a base and a quote asset separated by `/`, `-`, `_`, or `:` (for
//! example `BTC/USDT`, `eth-usdt`, or `SOL:USDC`), and also the common
//! concatenated form (`BTCUSDT`) when the quote is a well-known asset.
//! Input is trimmed and normalised to upper case, and every malformed
//! input is reported as a [`ParseError`] instead of panicking.

use std::fmt;
use std::str::FromStr;

/// Shortest accepted asset symbol, in characters.
pub const MIN_ASSET_LEN: usize = 2;

/// Longest accepted asset symbol, in characters.
pub const MAX_ASSET_LEN: usize = 12;

/// Quote assets recognised when splitting a concatenated symbol such as
/// `BTCUSDT`. Ordered longest-first so `FDUSD` wins over `USD`.
pub const KNOWN_QUOTES: &[&str] = &[
    "FDUSD", "USDT", "USDC", "BUSD", "TUSD", "DAI", "BTC", "ETH", "BNB", "USD", "EUR", "GBP",
    "TRY", "JPY", "AUD",
];

/// Quote assets treated as stablecoins by [`Pair::is_stable_quote`].
pub const STABLE_QUOTES: &[&str] = &["USDT", "USDC", "FDUSD", "BUSD", "TUSD", "DAI", "USD"];

/// Separators accepted between the base and quote assets.
pub const SEPARATORS: &[char] = &['/', '-', '_', ':'];

/// A parsed trading pair, for example base `BTC` and quote `USDT`.
///
/// Both fields are stored normalised: trimmed and upper case.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Pair {
    /// The asset being traded, for example `BTC` in `BTC/USDT`.
    pub base: String,
    /// The asset the price is quoted in, for example `USDT` in `BTC/USDT`.
    pub quote: String,
}

impl Pair {
    /// Builds a pair from raw base and quote strings, normalising and
    /// validating both. Fails if either asset is malformed or both are
    /// the same asset.
    pub fn new(base: &str, quote: &str) -> Result<Self, ParseError> {
        let base = normalize_asset(base)?;
        let quote = normalize_asset(quote)?;
        if base == quote {
            return Err(ParseError::SameAsset(base));
        }
        Ok(Self { base, quote })
    }

    /// The concatenated exchange-style symbol, for example `BTCUSDT`.
    pub fn symbol(&self) -> String {
        let mut symbol = String::with_capacity(self.base.len() + self.quote.len());
        symbol.push_str(&self.base);
        symbol.push_str(&self.quote);
        symbol
    }

    /// The slash form, for example `BTC/USDT`. Same as the `Display` impl.
    pub fn slash(&self) -> String {
        format!("{}/{}", self.base, self.quote)
    }

    /// The inverse pair, for example `USDT/BTC` for `BTC/USDT`.
    pub fn reversed(&self) -> Self {
        Self {
            base: self.quote.clone(),
            quote: self.base.clone(),
        }
    }

    /// Whether the quote asset is a recognised stablecoin or fiat dollar.
    pub fn is_stable_quote(&self) -> bool {
        STABLE_QUOTES.contains(&self.quote.as_str())
    }

    /// Whether `asset` (compared case-insensitively) is the base or quote.
    pub fn contains(&self, asset: &str) -> bool {
        let asset = asset.trim().to_ascii_uppercase();
        asset == self.base || asset == self.quote
    }
}

impl fmt::Display for Pair {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}", self.base, self.quote)
    }
}

impl FromStr for Pair {
    type Err = ParseError;

    fn from_str(input: &str) -> Result<Self, Self::Err> {
        parse_pair(input)
    }
}

/// Why a pair argument could not be parsed.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ParseError {
    /// The input was empty or only whitespace.
    Empty,
    /// No separator was present and no known quote suffix matched.
    MissingSeparator,
    /// More than one separator was present, as in `BTC/USDT/extra`.
    TooManySeparators,
    /// The separator was present but the base side was empty.
    EmptyBase,
    /// The separator was present but the quote side was empty.
    EmptyQuote,
    /// A character other than an ASCII letter or digit was found.
    InvalidCharacter(char),
    /// An asset symbol was shorter than [`MIN_ASSET_LEN`].
    AssetTooShort(String),
    /// An asset symbol was longer than [`MAX_ASSET_LEN`].
    AssetTooLong(String),
    /// Base and quote were the same asset, as in `BTC/BTC`.
    SameAsset(String),
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => write!(f, "pair is empty; expected a form like BTC/USDT"),
            Self::MissingSeparator => {
                write!(f, "pair has no separator; expected a form like BTC/USDT")
            }
            Self::TooManySeparators => {
                write!(f, "pair has more than one separator; expected BTC/USDT")
            }
            Self::EmptyBase => write!(f, "pair is missing its base asset, as in /USDT"),
            Self::EmptyQuote => write!(f, "pair is missing its quote asset, as in BTC/"),
            Self::InvalidCharacter(c) => {
                write!(
                    f,
                    "pair contains invalid character {c:?}; use letters and digits"
                )
            }
            Self::AssetTooShort(asset) => {
                write!(
                    f,
                    "asset {asset:?} is shorter than {MIN_ASSET_LEN} characters"
                )
            }
            Self::AssetTooLong(asset) => {
                write!(
                    f,
                    "asset {asset:?} is longer than {MAX_ASSET_LEN} characters"
                )
            }
            Self::SameAsset(asset) => {
                write!(f, "base and quote are both {asset}; they must differ")
            }
        }
    }
}

impl std::error::Error for ParseError {}

/// Normalises one asset symbol: trims, upper-cases, and validates that it
/// is 2 to 12 ASCII letters or digits containing at least one letter.
pub fn normalize_asset(input: &str) -> Result<String, ParseError> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err(ParseError::Empty);
    }
    for c in trimmed.chars() {
        if !c.is_ascii_alphanumeric() {
            return Err(ParseError::InvalidCharacter(c));
        }
    }
    if !trimmed.chars().any(|c| c.is_ascii_alphabetic()) {
        return Err(ParseError::InvalidCharacter(
            trimmed.chars().next().unwrap_or('?'),
        ));
    }
    let asset = trimmed.to_ascii_uppercase();
    if asset.len() < MIN_ASSET_LEN {
        return Err(ParseError::AssetTooShort(asset));
    }
    if asset.len() > MAX_ASSET_LEN {
        return Err(ParseError::AssetTooLong(asset));
    }
    Ok(asset)
}

/// Parses one pair argument such as `BTC/USDT`, `eth-usdt`, or `BTCUSDT`.
///
/// Surrounding whitespace is ignored and the result is upper case.
/// Concatenated input is only split when it ends with a quote from
/// [`KNOWN_QUOTES`] and leaves a base of at least [`MIN_ASSET_LEN`]
/// characters, so ambiguous input is an error rather than a guess.
pub fn parse_pair(input: &str) -> Result<Pair, ParseError> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err(ParseError::Empty);
    }
    if let Some(c) = trimmed.chars().find(|c| c.is_whitespace()) {
        return Err(ParseError::InvalidCharacter(c));
    }

    let separator_count = trimmed.chars().filter(|c| SEPARATORS.contains(c)).count();
    if separator_count > 1 {
        return Err(ParseError::TooManySeparators);
    }
    if separator_count == 1 {
        let mut parts = trimmed.split(|c| SEPARATORS.contains(&c));
        let base = parts.next().unwrap_or_default();
        let quote = parts.next().unwrap_or_default();
        if base.is_empty() {
            return Err(ParseError::EmptyBase);
        }
        if quote.is_empty() {
            return Err(ParseError::EmptyQuote);
        }
        return Pair::new(base, quote);
    }

    let upper = trimmed.to_ascii_uppercase();
    for quote in KNOWN_QUOTES {
        if let Some(base) = upper.strip_suffix(quote) {
            if base.len() >= MIN_ASSET_LEN {
                return Pair::new(base, quote);
            }
        }
    }
    // No known quote matched: surface a character error if there is one,
    // otherwise report the missing separator.
    normalize_asset(trimmed)?;
    Err(ParseError::MissingSeparator)
}

/// Parses a comma- or semicolon-separated list of pairs, as in
/// `BTC/USDT, ETH/USDT`. Empty input yields an empty list; an empty entry
/// inside the list (such as a trailing comma) is an error.
pub fn parse_pair_list(input: &str) -> Result<Vec<Pair>, ParseError> {
    if input.trim().is_empty() {
        return Ok(Vec::new());
    }
    let mut pairs = Vec::new();
    for entry in input.split([',', ';']) {
        pairs.push(parse_pair(entry)?);
    }
    Ok(pairs)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_slash_form_and_normalises_case() {
        let pair = parse_pair("  btc/usdt  ").expect("valid pair");
        assert_eq!(pair.base, "BTC");
        assert_eq!(pair.quote, "USDT");
        assert_eq!(pair.symbol(), "BTCUSDT");
        assert_eq!(pair.to_string(), "BTC/USDT");
        assert!(pair.is_stable_quote());
        assert!(pair.contains("btc"));
        assert!(!pair.contains("ETH"));
    }

    #[test]
    fn parses_alternate_separators_and_concatenated_form() {
        assert_eq!(parse_pair("ETH-USDT").expect("dash").slash(), "ETH/USDT");
        assert_eq!(
            parse_pair("sol_usdc").expect("underscore").slash(),
            "SOL/USDC"
        );
        assert_eq!(parse_pair("ADA:BTC").expect("colon").slash(), "ADA/BTC");
        assert_eq!(parse_pair("BTCUSDT").expect("concat").slash(), "BTC/USDT");
        assert_eq!(parse_pair("ETHBTC").expect("concat btc").slash(), "ETH/BTC");
        // Longest known quote wins: FDUSD, not USD.
        assert_eq!(parse_pair("BTCFDUSD").expect("fdusd").quote, "FDUSD");
    }

    #[test]
    fn rejects_malformed_input_without_panicking() {
        assert_eq!(parse_pair(""), Err(ParseError::Empty));
        assert_eq!(parse_pair("   "), Err(ParseError::Empty));
        assert_eq!(parse_pair("/USDT"), Err(ParseError::EmptyBase));
        assert_eq!(parse_pair("BTC/"), Err(ParseError::EmptyQuote));
        assert_eq!(
            parse_pair("BTC/USDT/ETH"),
            Err(ParseError::TooManySeparators)
        );
        assert_eq!(
            parse_pair("BTC USDT"),
            Err(ParseError::InvalidCharacter(' '))
        );
        assert_eq!(
            parse_pair("BTC/USDT!"),
            Err(ParseError::InvalidCharacter('!'))
        );
        assert_eq!(
            parse_pair("BTC/BTC"),
            Err(ParseError::SameAsset("BTC".to_string()))
        );
        assert_eq!(parse_pair("XYZQQQ"), Err(ParseError::MissingSeparator));
        assert_eq!(
            parse_pair("B/USDT"),
            Err(ParseError::AssetTooShort("B".to_string()))
        );
        assert!(matches!(
            parse_pair("ABCDEFGHIJKLM/USDT"),
            Err(ParseError::AssetTooLong(_))
        ));
    }

    #[test]
    fn parses_lists_and_reverses() {
        let pairs = parse_pair_list("BTC/USDT, eth-usdt; SOLUSDC").expect("list");
        assert_eq!(pairs.len(), 3);
        assert_eq!(pairs[2].slash(), "SOL/USDC");
        assert_eq!(pairs[0].reversed().slash(), "USDT/BTC");
        assert!(parse_pair_list("").expect("empty list").is_empty());
        assert!(parse_pair_list("BTC/USDT,").is_err());
    }

    #[test]
    fn from_str_and_new_agree_with_parse_pair() {
        let via_str: Pair = "doge/usdt".parse().expect("from str");
        assert_eq!(via_str, parse_pair("DOGE/USDT").expect("parse pair"));
        assert_eq!(Pair::new("doge", "usdt").expect("new"), via_str);
        assert!(Pair::new("BTC", "btc").is_err());
        assert!(!parse_pair("ETH/BTC").expect("pair").is_stable_quote());
    }
}
