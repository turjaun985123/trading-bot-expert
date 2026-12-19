//! Symbol validation and allowlisting for Step 3 configuration.
//!
//! The owner gate for this step is a single pair: `BTCUSDT` on the
//! 15-minute timeframe. This module keeps two questions separate:
//!
//! 1. Is a string syntactically a plausible exchange symbol?
//!    ([`validate_symbol`])
//! 2. Is that symbol allowed by the current configuration?
//!    ([`SymbolAllowlist::check`])
//!
//! A syntactically valid symbol such as `ETHUSDT` is still refused by
//! the default allowlist, which contains only `BTCUSDT`. Widening the
//! set must be an explicit configuration choice, never a side effect
//! of parsing.
//!
//! Validation is deliberately strict and never repairs input:
//! lowercase, surrounding or embedded whitespace, separators, and
//! empty or over-long values are rejected rather than trimmed or
//! upper-cased silently. A configuration typo should surface as an
//! error at startup, not as a subscription to a different pair.
//!
//! This module is pure logic: no network, file, or environment access,
//! and no credentials of any kind.

use std::fmt;
use std::str::FromStr;

/// The default (and, for Step 3, only) trading symbol.
pub const DEFAULT_SYMBOL: &str = "BTCUSDT";

/// Shortest accepted symbol length, in bytes.
///
/// Five bytes leaves room for a short base asset plus a short quote
/// asset while still rejecting fragments such as `BTC` alone.
pub const MIN_SYMBOL_LEN: usize = 5;

/// Longest accepted symbol length, in bytes.
///
/// Real spot symbols are far shorter than this; the bound exists so a
/// pasted blob of text is rejected by length before it is scanned.
pub const MAX_SYMBOL_LEN: usize = 20;

/// Known quote assets, longest first so suffix matching prefers
/// `FDUSD`/`USDT` over the `USD` they end with.
///
/// This list is only used to split a symbol into base and quote for
/// display purposes; it never widens the allowlist.
pub const KNOWN_QUOTES: &[&str] = &[
    "FDUSD", "USDT", "USDC", "BUSD", "TUSD", "USDP", "DAI", "BTC", "ETH", "BNB", "XRP", "SOL",
    "USD", "EUR", "GBP", "TRY", "BRL", "JPY", "AUD",
];

/// Why a symbol was rejected.
///
/// Indices are byte offsets into the original input, so a caller can
/// point at the offending character in a configuration file.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum SymbolError {
    /// The input was the empty string.
    Empty,
    /// The input was shorter than [`MIN_SYMBOL_LEN`] bytes.
    TooShort {
        /// Actual byte length of the input.
        len: usize,
        /// Minimum accepted byte length.
        min: usize,
    },
    /// The input was longer than [`MAX_SYMBOL_LEN`] bytes.
    TooLong {
        /// Actual byte length of the input.
        len: usize,
        /// Maximum accepted byte length.
        max: usize,
    },
    /// A lowercase ASCII letter was found; symbols are uppercase only.
    Lowercase {
        /// Byte offset of the first lowercase letter.
        index: usize,
    },
    /// Whitespace was found; input is never trimmed silently.
    Whitespace {
        /// Byte offset of the first whitespace character.
        index: usize,
    },
    /// A character other than `A-Z` or `0-9` was found.
    InvalidCharacter {
        /// Byte offset of the offending character.
        index: usize,
        /// The offending character.
        ch: char,
    },
    /// The symbol contained digits but no letters at all.
    NoLetters,
    /// The symbol is syntactically valid but not on the allowlist.
    NotAllowed {
        /// The rejected symbol, exactly as supplied.
        symbol: String,
    },
    /// An allowlist was built from zero symbols.
    EmptyAllowlist,
}

impl fmt::Display for SymbolError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SymbolError::Empty => write!(f, "symbol must not be empty"),
            SymbolError::TooShort { len, min } => {
                write!(f, "symbol is {len} bytes, shorter than the minimum {min}")
            }
            SymbolError::TooLong { len, max } => {
                write!(f, "symbol is {len} bytes, longer than the maximum {max}")
            }
            SymbolError::Lowercase { index } => {
                write!(
                    f,
                    "symbol must be uppercase; lowercase letter at byte {index}"
                )
            }
            SymbolError::Whitespace { index } => {
                write!(
                    f,
                    "symbol must not contain whitespace; found at byte {index}"
                )
            }
            SymbolError::InvalidCharacter { index, ch } => {
                write!(
                    f,
                    "symbol contains invalid character {ch:?} at byte {index}"
                )
            }
            SymbolError::NoLetters => {
                write!(f, "symbol must contain at least one letter")
            }
            SymbolError::NotAllowed { symbol } => {
                write!(f, "symbol {symbol} is not on the allowlist")
            }
            SymbolError::EmptyAllowlist => {
                write!(f, "symbol allowlist must contain at least one symbol")
            }
        }
    }
}

impl std::error::Error for SymbolError {}

/// A symbol that has passed [`validate_symbol`].
///
/// The text is stored exactly as supplied: validation rejects
/// anything that would need normalising, so there is nothing to
/// rewrite. Holding this type is proof the syntax checks passed,
/// but not proof the symbol is allowed; use
/// [`SymbolAllowlist::check`] for that gate.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ValidatedSymbol {
    text: String,
}

impl ValidatedSymbol {
    /// Parses and validates a symbol; same as [`validate_symbol`].
    pub fn parse(input: &str) -> Result<ValidatedSymbol, SymbolError> {
        validate_symbol(input)
    }

    /// The symbol text, exactly as supplied.
    pub fn as_str(&self) -> &str {
        &self.text
    }

    /// Byte length of the symbol.
    pub fn len(&self) -> usize {
        self.text.len()
    }

    /// Whether the symbol is empty. Always `false` for a validated
    /// symbol; present so `len` has its conventional companion.
    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    /// Whether this is the Step 3 default symbol, `BTCUSDT`.
    pub fn is_default(&self) -> bool {
        self.text == DEFAULT_SYMBOL
    }

    /// The known quote asset this symbol ends with, if any.
    pub fn quote(&self) -> Option<&str> {
        split_base_quote(&self.text).map(|(_, quote)| quote)
    }

    /// The base asset: everything before the known quote suffix.
    pub fn base(&self) -> Option<&str> {
        split_base_quote(&self.text).map(|(base, _)| base)
    }

    /// Whether the symbol ends with a quote from [`KNOWN_QUOTES`]
    /// and still leaves a non-empty base asset.
    pub fn has_known_quote(&self) -> bool {
        self.quote().is_some()
    }
}

impl Default for ValidatedSymbol {
    /// The Step 3 default symbol, `BTCUSDT`.
    fn default() -> Self {
        default_symbol()
    }
}

impl fmt::Display for ValidatedSymbol {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.text)
    }
}

impl AsRef<str> for ValidatedSymbol {
    fn as_ref(&self) -> &str {
        &self.text
    }
}

impl From<ValidatedSymbol> for String {
    fn from(symbol: ValidatedSymbol) -> String {
        symbol.text
    }
}

impl FromStr for ValidatedSymbol {
    type Err = SymbolError;

    fn from_str(input: &str) -> Result<ValidatedSymbol, SymbolError> {
        validate_symbol(input)
    }
}

/// The Step 3 default symbol as a validated value.
pub fn default_symbol() -> ValidatedSymbol {
    ValidatedSymbol {
        text: DEFAULT_SYMBOL.to_owned(),
    }
}

/// Validates symbol syntax without consulting any allowlist.
///
/// Accepted: [`MIN_SYMBOL_LEN`] to [`MAX_SYMBOL_LEN`] bytes, made
/// only of `A-Z` and `0-9`, containing at least one letter. Digits
/// may appear anywhere, so assets such as `1INCHUSDT` remain
/// expressible if a future step allowlists them.
///
/// Rejected, never repaired: empty input, lowercase letters,
/// whitespace anywhere (including padding), separators such as
/// `-`, `_`, or `/`, non-ASCII text, and all-digit strings.
///
/// Length is checked before characters are scanned, so an oversized
/// input is refused without walking it.
pub fn validate_symbol(input: &str) -> Result<ValidatedSymbol, SymbolError> {
    if input.is_empty() {
        return Err(SymbolError::Empty);
    }
    if input.len() > MAX_SYMBOL_LEN {
        return Err(SymbolError::TooLong {
            len: input.len(),
            max: MAX_SYMBOL_LEN,
        });
    }
    if input.len() < MIN_SYMBOL_LEN {
        return Err(SymbolError::TooShort {
            len: input.len(),
            min: MIN_SYMBOL_LEN,
        });
    }

    let mut has_letter = false;
    for (index, ch) in input.char_indices() {
        if ch.is_whitespace() {
            return Err(SymbolError::Whitespace { index });
        }
        if ch.is_ascii_lowercase() {
            return Err(SymbolError::Lowercase { index });
        }
        if ch.is_ascii_uppercase() {
            has_letter = true;
        } else if !ch.is_ascii_digit() {
            return Err(SymbolError::InvalidCharacter { index, ch });
        }
    }
    if !has_letter {
        return Err(SymbolError::NoLetters);
    }

    Ok(ValidatedSymbol {
        text: input.to_owned(),
    })
}

/// Whether `input` passes [`validate_symbol`], discarding the reason.
pub fn is_valid_symbol(input: &str) -> bool {
    validate_symbol(input).is_ok()
}

/// An uppercase repair suggestion for input rejected only for case.
///
/// Returns `Some` only when upper-casing the input yields a valid
/// symbol and the input was not already valid. This exists so a
/// caller can print "did you mean `BTCUSDT`?"; it is never applied
/// automatically.
pub fn uppercase_suggestion(input: &str) -> Option<String> {
    if is_valid_symbol(input) {
        return None;
    }
    let upper = input.to_ascii_uppercase();
    is_valid_symbol(&upper).then_some(upper)
}

/// Splits a symbol into `(base, quote)` using [`KNOWN_QUOTES`].
///
/// Returns `None` when no known quote suffix matches or the match
/// would leave an empty base. The input is not validated first;
/// callers wanting that guarantee should pass a [`ValidatedSymbol`]
/// through its `base`/`quote` methods instead.
pub fn split_base_quote(symbol: &str) -> Option<(&str, &str)> {
    let quote = KNOWN_QUOTES
        .iter()
        .copied()
        .find(|quote| symbol.len() > quote.len() && symbol.ends_with(quote))?;
    let base_len = symbol.len().saturating_sub(quote.len());
    let base = symbol.get(..base_len)?;
    Some((base, quote))
}

/// The set of symbols a configuration permits.
///
/// The default allowlist contains exactly [`DEFAULT_SYMBOL`].
/// Building a wider list validates every entry and removes
/// duplicates while preserving first-seen order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SymbolAllowlist {
    symbols: Vec<String>,
}

impl SymbolAllowlist {
    /// The Step 3 allowlist: `BTCUSDT` and nothing else.
    pub fn new() -> SymbolAllowlist {
        SymbolAllowlist {
            symbols: vec![DEFAULT_SYMBOL.to_owned()],
        }
    }

    /// Builds an allowlist from explicit entries.
    ///
    /// Every entry must pass [`validate_symbol`]; the first failure
    /// aborts the build. An empty slice is an error rather than a
    /// list that silently refuses everything. Duplicates are dropped.
    pub fn from_symbols(symbols: &[&str]) -> Result<SymbolAllowlist, SymbolError> {
        if symbols.is_empty() {
            return Err(SymbolError::EmptyAllowlist);
        }
        let mut allowed: Vec<String> = Vec::new();
        for entry in symbols {
            let validated = validate_symbol(entry)?;
            if !allowed
                .iter()
                .any(|existing| existing == validated.as_str())
            {
                allowed.push(validated.text);
            }
        }
        Ok(SymbolAllowlist { symbols: allowed })
    }

    /// The default allowlist plus explicitly named extras.
    ///
    /// Extras are validated like [`SymbolAllowlist::from_symbols`]
    /// entries; repeating the default symbol is harmless.
    pub fn with_additional(extras: &[&str]) -> Result<SymbolAllowlist, SymbolError> {
        let mut entries: Vec<&str> = vec![DEFAULT_SYMBOL];
        entries.extend_from_slice(extras);
        SymbolAllowlist::from_symbols(&entries)
    }

    /// The allowed symbols, in first-seen order.
    pub fn symbols(&self) -> &[String] {
        &self.symbols
    }

    /// How many distinct symbols are allowed.
    pub fn len(&self) -> usize {
        self.symbols.len()
    }

    /// Whether no symbol is allowed. Construction prevents this, so
    /// it is `false` for any list built through this module.
    pub fn is_empty(&self) -> bool {
        self.symbols.is_empty()
    }

    /// Whether `candidate` is on the list, compared exactly.
    ///
    /// Case matters: `btcusdt` is not a member of a list holding
    /// `BTCUSDT`. Syntax is not checked here; see
    /// [`SymbolAllowlist::check`] for the combined gate.
    pub fn contains(&self, candidate: &str) -> bool {
        self.symbols.iter().any(|symbol| symbol == candidate)
    }

    /// Whether an already-validated symbol is on the list.
    pub fn contains_validated(&self, candidate: &ValidatedSymbol) -> bool {
        self.contains(candidate.as_str())
    }

    /// Whether the Step 3 default symbol is allowed by this list.
    pub fn allows_default(&self) -> bool {
        self.contains(DEFAULT_SYMBOL)
    }

    /// The full gate: validate syntax, then require membership.
    pub fn check(&self, input: &str) -> Result<ValidatedSymbol, SymbolError> {
        let validated = validate_symbol(input)?;
        if self.contains_validated(&validated) {
            Ok(validated)
        } else {
            Err(SymbolError::NotAllowed {
                symbol: validated.text,
            })
        }
    }
}

impl Default for SymbolAllowlist {
    /// Same as [`SymbolAllowlist::new`]: only `BTCUSDT`.
    fn default() -> Self {
        SymbolAllowlist::new()
    }
}

/// Resolves an optional configured symbol against an allowlist.
///
/// `None` means "not configured" and resolves to [`DEFAULT_SYMBOL`]
/// if the allowlist permits it. `Some` is always checked as given:
/// in particular `Some("")` is an error, not a request for the
/// default, so a blanked-out config value cannot silently change
/// which pair the bot watches.
pub fn resolve_symbol(
    configured: Option<&str>,
    allowlist: &SymbolAllowlist,
) -> Result<ValidatedSymbol, SymbolError> {
    match configured {
        Some(input) => allowlist.check(input),
        None => allowlist.check(DEFAULT_SYMBOL),
    }
}

/// Resolves an optional configured symbol against the default
/// allowlist, which permits only `BTCUSDT`.
pub fn resolve_symbol_or_default(configured: Option<&str>) -> Result<ValidatedSymbol, SymbolError> {
    resolve_symbol(configured, &SymbolAllowlist::new())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_symbol_is_btcusdt_and_allowed() {
        let symbol = default_symbol();
        assert_eq!(symbol.as_str(), "BTCUSDT");
        assert!(symbol.is_default());
        assert_eq!(ValidatedSymbol::default(), symbol);
        assert!(SymbolAllowlist::new().allows_default());
        assert_eq!(SymbolAllowlist::default().symbols()[0], "BTCUSDT");
    }

    #[test]
    fn empty_and_short_symbols_are_rejected() {
        assert_eq!(validate_symbol(""), Err(SymbolError::Empty));
        let short_err = validate_symbol("BTC").unwrap_err();
        assert_eq!(
            short_err,
            SymbolError::TooShort {
                len: 3,
                min: MIN_SYMBOL_LEN
            }
        );
        assert!(!is_valid_symbol(""));
    }

    #[test]
    fn too_long_symbol_is_rejected_by_length() {
        let long = "A".repeat(MAX_SYMBOL_LEN + 1);
        let long_err = validate_symbol(&long).unwrap_err();
        let expected = SymbolError::TooLong {
            len: MAX_SYMBOL_LEN + 1,
            max: MAX_SYMBOL_LEN,
        };
        assert_eq!(long_err, expected);
        let at_limit = "A".repeat(MAX_SYMBOL_LEN);
        assert!(validate_symbol(&at_limit).is_ok());
    }

    #[test]
    fn lowercase_is_rejected_not_repaired() {
        assert_eq!(
            validate_symbol("btcusdt"),
            Err(SymbolError::Lowercase { index: 0 })
        );
        assert_eq!(
            validate_symbol("BTCusdt"),
            Err(SymbolError::Lowercase { index: 3 })
        );
        assert_eq!(uppercase_suggestion("btcusdt"), Some("BTCUSDT".to_owned()));
        assert_eq!(uppercase_suggestion("BTCUSDT"), None);
        assert_eq!(uppercase_suggestion("btc-usdt"), None);
    }

    #[test]
    fn whitespace_and_separators_are_rejected() {
        assert_eq!(
            validate_symbol(" BTCUSDT"),
            Err(SymbolError::Whitespace { index: 0 })
        );
        assert_eq!(
            validate_symbol("BTCUSDT "),
            Err(SymbolError::Whitespace { index: 7 })
        );
        assert_eq!(
            validate_symbol("BTC USDT"),
            Err(SymbolError::Whitespace { index: 3 })
        );
        let dash_err = validate_symbol("BTC-USDT").unwrap_err();
        assert_eq!(
            dash_err,
            SymbolError::InvalidCharacter { index: 3, ch: '-' }
        );
        let slash_err = validate_symbol("BTC/USDT").unwrap_err();
        assert_eq!(
            slash_err,
            SymbolError::InvalidCharacter { index: 3, ch: '/' }
        );
        assert!(validate_symbol("BTC_USDT").is_err());
        assert!(validate_symbol("BTCUSDT.").is_err());
    }

    #[test]
    fn non_ascii_and_all_digit_symbols_are_rejected() {
        assert!(matches!(
            validate_symbol("BTCUSDTé"),
            Err(SymbolError::InvalidCharacter { .. })
        ));
        assert_eq!(validate_symbol("1234567"), Err(SymbolError::NoLetters));
        assert!(validate_symbol("1INCHUSDT").is_ok());
    }

    #[test]
    fn valid_but_unlisted_symbol_is_refused_by_default() {
        assert!(validate_symbol("ETHUSDT").is_ok());
        let err = SymbolAllowlist::new().check("ETHUSDT").unwrap_err();
        assert_eq!(
            err,
            SymbolError::NotAllowed {
                symbol: "ETHUSDT".to_owned()
            }
        );
        assert!(!SymbolAllowlist::new().contains("btcusdt"));
        assert!(SymbolAllowlist::new().contains("BTCUSDT"));
    }

    #[test]
    fn explicit_allowlist_widens_and_deduplicates() {
        let list = SymbolAllowlist::from_symbols(&["ETHUSDT", "BTCUSDT", "ETHUSDT"])
            .expect("valid entries");
        assert_eq!(list.len(), 2);
        assert!(!list.is_empty());
        assert_eq!(list.symbols()[0], "ETHUSDT");
        assert_eq!(list.symbols()[1], "BTCUSDT");
        assert!(list.check("ETHUSDT").is_ok());

        let widened = SymbolAllowlist::with_additional(&["ETHUSDT"]).expect("valid extra");
        assert_eq!(widened.len(), 2);
        assert!(widened.allows_default());
    }

    #[test]
    fn allowlist_construction_rejects_bad_entries() {
        assert_eq!(
            SymbolAllowlist::from_symbols(&[]),
            Err(SymbolError::EmptyAllowlist)
        );
        let err = SymbolAllowlist::from_symbols(&["BTCUSDT", "ethusdt"]).unwrap_err();
        assert_eq!(err, SymbolError::Lowercase { index: 0 });
        assert!(SymbolAllowlist::with_additional(&[""]).is_err());
    }

    #[test]
    fn resolve_defaults_only_when_unconfigured() {
        let resolved = resolve_symbol_or_default(None).expect("default resolves");
        assert_eq!(resolved.as_str(), DEFAULT_SYMBOL);
        assert_eq!(resolve_symbol_or_default(Some("")), Err(SymbolError::Empty));
        assert!(resolve_symbol_or_default(Some("btcusdt")).is_err());
        assert!(resolve_symbol_or_default(Some("ETHUSDT")).is_err());
        assert_eq!(
            resolve_symbol_or_default(Some("BTCUSDT")).expect("listed"),
            default_symbol()
        );
    }

    #[test]
    fn resolve_refuses_default_when_list_excludes_it() {
        let list = SymbolAllowlist::from_symbols(&["ETHUSDT"]).expect("valid entry");
        assert!(!list.allows_default());
        let err = resolve_symbol(None, &list).unwrap_err();
        assert_eq!(
            err,
            SymbolError::NotAllowed {
                symbol: "BTCUSDT".to_owned()
            }
        );
        assert!(resolve_symbol(Some("ETHUSDT"), &list).is_ok());
    }

    #[test]
    fn base_and_quote_split_on_known_suffixes() {
        let symbol = default_symbol();
        assert_eq!(symbol.base(), Some("BTC"));
        assert_eq!(symbol.quote(), Some("USDT"));
        assert!(symbol.has_known_quote());
        assert_eq!(split_base_quote("ETHBTC"), Some(("ETH", "BTC")));
        assert_eq!(split_base_quote("BTCFDUSD"), Some(("BTC", "FDUSD")));
        assert_eq!(split_base_quote("BTCXYZ"), None);
        assert_eq!(split_base_quote("USDT"), None);
        assert_eq!(split_base_quote(""), None);
    }

    #[test]
    fn validated_symbol_round_trips_through_text() {
        let parsed: ValidatedSymbol = "BTCUSDT".parse().expect("valid symbol");
        assert_eq!(parsed.to_string(), "BTCUSDT");
        assert_eq!(parsed.len(), 7);
        assert!(!parsed.is_empty());
        assert_eq!(AsRef::<str>::as_ref(&parsed), "BTCUSDT");
        let owned: String = parsed.into();
        assert_eq!(owned, "BTCUSDT");
        assert!("btcusdt".parse::<ValidatedSymbol>().is_err());
    }

    #[test]
    fn error_messages_name_the_problem() {
        assert!(SymbolError::Empty.to_string().contains("empty"));
        assert!(SymbolError::Lowercase { index: 2 }
            .to_string()
            .contains("uppercase"));
        let not_allowed = SymbolError::NotAllowed {
            symbol: "ETHUSDT".to_owned(),
        };
        assert!(not_allowed.to_string().contains("ETHUSDT"));
    }
}
