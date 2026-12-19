//! Canonical string normalization for recorded dataset prices and volumes.
//!
//! Recorded candle data arrives as decimal strings whose formatting varies
//! (`"67234.1"`, `"067234.10000000"`, `"+67234.10"`). Before such values are
//! compared, hashed, or written back out, this module maps them onto one
//! canonical form using integer arithmetic only — never binary floats:
//!
//! * **prices** — exactly two fractional digits (cents), e.g. `"67234.10"`;
//! * **volumes** — exactly eight fractional digits, e.g. `"1.50000000"`.
//!
//! Normalization rounds half away from zero when the input carries more
//! fractional digits than the canonical scale, so it can be lossy; the
//! `*_exact` entry points reject such input instead. Prices and volumes
//! must not be negative (a signed zero such as `"-0.00"` is accepted and
//! canonicalizes to `"0.00"`). Exponents, thousand separators, underscores,
//! and currency symbols are rejected. Surrounding whitespace is trimmed
//! before parsing, but a string with surrounding whitespace is not itself
//! canonical.
//!
//! Normalization is idempotent, and parsing a canonical string back to its
//! integer units and re-formatting reproduces it exactly. Pure logic: no
//! I/O, no network, no credentials; value sanity checks belong elsewhere.

use std::fmt;

/// Fractional digits in a canonical price string.
pub const PRICE_DECIMALS: u32 = 2;

/// Fractional digits in a canonical volume string.
pub const VOLUME_DECIMALS: u32 = 8;

/// Cents per whole price unit.
pub const CENTS_PER_UNIT: i128 = 100;

/// Scaled units per whole volume unit (10^8).
pub const VOLUME_UNITS_PER_UNIT: i128 = 100_000_000;

/// Why a price or volume string could not be normalized.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NormalizeError {
    /// Input was empty or only whitespace.
    Empty,
    /// Input had a sign and/or decimal point but no digits, e.g. `"-"`.
    MissingDigits,
    /// Input contained a character other than digits, one `.`, or a sign.
    InvalidCharacter(char),
    /// Input contained more than one decimal point.
    MultipleDecimalPoints,
    /// Input was negative; prices and volumes must not be.
    Negative,
    /// Exact mode met non-zero digits beyond the canonical scale.
    ExcessPrecision,
    /// The value does not fit in an `i128` at the canonical scale.
    Overflow,
}

impl fmt::Display for NormalizeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => write!(f, "value string is empty"),
            Self::MissingDigits => write!(f, "value string has no digits"),
            Self::InvalidCharacter(c) => write!(f, "invalid character in value: {c:?}"),
            Self::MultipleDecimalPoints => write!(f, "value string has multiple decimal points"),
            Self::Negative => write!(f, "price/volume must not be negative"),
            Self::ExcessPrecision => {
                write!(f, "non-zero digits beyond the canonical scale")
            }
            Self::Overflow => write!(f, "value is out of range for i128 at this scale"),
        }
    }
}

impl std::error::Error for NormalizeError {}

/// A price and volume normalized together, in both string and unit form.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct NormalizedPriceVolume {
    /// Canonical price string with exactly two fractional digits.
    pub price: String,
    /// The same price in integer cents.
    pub price_cents: i128,
    /// Canonical volume string with exactly eight fractional digits.
    pub volume: String,
    /// The same volume in integer 1e-8 units.
    pub volume_units: i128,
}

/// Whether excess fractional digits round or are rejected.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ExcessMode {
    /// Round half away from zero at the canonical scale.
    RoundHalfAway,
    /// Reject any non-zero digit beyond the canonical scale.
    Exact,
}

/// Parses a non-negative decimal string into units scaled by `10^decimals`.
fn parse_scaled(input: &str, decimals: u32, mode: ExcessMode) -> Result<i128, NormalizeError> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err(NormalizeError::Empty);
    }
    let (negative, rest) = match trimmed.strip_prefix('-') {
        Some(stripped) => (true, stripped),
        None => (false, trimmed.strip_prefix('+').unwrap_or(trimmed)),
    };
    if rest.is_empty() {
        return Err(NormalizeError::MissingDigits);
    }
    if rest.matches('.').count() > 1 {
        return Err(NormalizeError::MultipleDecimalPoints);
    }
    let (int_part, frac_part) = match rest.split_once('.') {
        Some((int_part, frac_part)) => (int_part, frac_part),
        None => (rest, ""),
    };
    if int_part.is_empty() && frac_part.is_empty() {
        return Err(NormalizeError::MissingDigits);
    }
    for c in int_part.chars().chain(frac_part.chars()) {
        if !c.is_ascii_digit() {
            return Err(NormalizeError::InvalidCharacter(c));
        }
    }
    if negative && int_part.chars().chain(frac_part.chars()).any(|c| c != '0') {
        return Err(NormalizeError::Negative);
    }

    let mut int_value: i128 = 0;
    for c in int_part.chars() {
        let digit = i128::from(c.to_digit(10).unwrap_or(0));
        int_value = int_value
            .checked_mul(10)
            .and_then(|value| value.checked_add(digit))
            .ok_or(NormalizeError::Overflow)?;
    }

    let mut kept_value: i128 = 0;
    let mut kept_count: u32 = 0;
    for c in frac_part.chars().take(decimals as usize) {
        kept_value = kept_value * 10 + i128::from(c.to_digit(10).unwrap_or(0));
        kept_count += 1;
    }
    while kept_count < decimals {
        kept_value *= 10;
        kept_count += 1;
    }

    let mut excess = frac_part.chars().skip(decimals as usize);
    let first_excess = excess.next();
    let excess_nonzero = match first_excess {
        Some(c) => c != '0' || excess.any(|c| c != '0'),
        None => false,
    };
    if excess_nonzero && mode == ExcessMode::Exact {
        return Err(NormalizeError::ExcessPrecision);
    }

    let scale = 10_i128.pow(decimals);
    let mut magnitude = int_value
        .checked_mul(scale)
        .and_then(|value| value.checked_add(kept_value))
        .ok_or(NormalizeError::Overflow)?;
    // Half away from zero: values here are non-negative, so a first excess
    // digit of 5 or more (a tie or above) rounds the magnitude up.
    let first_excess_digit = first_excess.and_then(|c| c.to_digit(10)).unwrap_or(0);
    if mode == ExcessMode::RoundHalfAway && first_excess_digit >= 5 {
        magnitude = magnitude.checked_add(1).ok_or(NormalizeError::Overflow)?;
    }
    Ok(magnitude)
}

/// Formats scaled units with exactly `decimals` fractional digits.
fn format_scaled(value: i128, decimals: u32) -> String {
    let divisor = 10_u128.pow(decimals);
    let magnitude = value.unsigned_abs();
    let int_part = magnitude / divisor;
    let frac_part = magnitude % divisor;
    let sign = if value < 0 { "-" } else { "" };
    format!(
        "{sign}{int_part}.{frac_part:0width$}",
        width = decimals as usize
    )
}

/// Parses a price string into integer cents, rounding half away from zero
/// past the second fractional digit. E.g. `"67234.105"` becomes `6_723_411`.
pub fn price_str_to_cents(input: &str) -> Result<i128, NormalizeError> {
    parse_scaled(input, PRICE_DECIMALS, ExcessMode::RoundHalfAway)
}

/// Like [`price_str_to_cents`], but rejects excess precision.
pub fn price_str_to_cents_exact(input: &str) -> Result<i128, NormalizeError> {
    parse_scaled(input, PRICE_DECIMALS, ExcessMode::Exact)
}

/// Formats integer cents as a canonical price string, e.g. `6_723_410`
/// becomes `"67234.10"` and `5` becomes `"0.05"`.
pub fn cents_to_price_str(cents: i128) -> String {
    format_scaled(cents, PRICE_DECIMALS)
}

/// Normalizes a price string to canonical two-decimal form, rounding half
/// away from zero. E.g. `"067234.1"` becomes `"67234.10"`.
pub fn normalize_price_str(input: &str) -> Result<String, NormalizeError> {
    price_str_to_cents(input).map(cents_to_price_str)
}

/// Like [`normalize_price_str`], but rejects excess precision.
pub fn normalize_price_str_exact(input: &str) -> Result<String, NormalizeError> {
    price_str_to_cents_exact(input).map(cents_to_price_str)
}

/// Parses a volume string into integer 1e-8 units, rounding half away
/// from zero past the eighth fractional digit.
pub fn volume_str_to_units(input: &str) -> Result<i128, NormalizeError> {
    parse_scaled(input, VOLUME_DECIMALS, ExcessMode::RoundHalfAway)
}

/// Like [`volume_str_to_units`], but rejects excess precision.
pub fn volume_str_to_units_exact(input: &str) -> Result<i128, NormalizeError> {
    parse_scaled(input, VOLUME_DECIMALS, ExcessMode::Exact)
}

/// Formats integer 1e-8 units as a canonical volume string, e.g.
/// `150_000_000` becomes `"1.50000000"` and `1` becomes `"0.00000001"`.
pub fn units_to_volume_str(units: i128) -> String {
    format_scaled(units, VOLUME_DECIMALS)
}

/// Normalizes a volume string to canonical eight-decimal form, rounding
/// half away from zero. E.g. `"1.5"` becomes `"1.50000000"`.
pub fn normalize_volume_str(input: &str) -> Result<String, NormalizeError> {
    volume_str_to_units(input).map(units_to_volume_str)
}

/// Like [`normalize_volume_str`], but rejects excess precision.
pub fn normalize_volume_str_exact(input: &str) -> Result<String, NormalizeError> {
    volume_str_to_units_exact(input).map(units_to_volume_str)
}

/// Normalizes a price/volume pair together, returning both the canonical
/// strings and their integer units so callers need not parse twice.
pub fn normalize_price_volume(
    price: &str,
    volume: &str,
) -> Result<NormalizedPriceVolume, NormalizeError> {
    let price_cents = price_str_to_cents(price)?;
    let volume_units = volume_str_to_units(volume)?;
    Ok(NormalizedPriceVolume {
        price: cents_to_price_str(price_cents),
        price_cents,
        volume: units_to_volume_str(volume_units),
        volume_units,
    })
}

/// True when `input` is already a canonical price string: exactly two
/// fractional digits, no sign, no leading zeros, no surrounding space.
pub fn is_canonical_price_str(input: &str) -> bool {
    normalize_price_str(input).is_ok_and(|normalized| normalized == input)
}

/// True when `input` is already a canonical volume string: exactly eight
/// fractional digits, no sign, no leading zeros, no surrounding space.
pub fn is_canonical_volume_str(input: &str) -> bool {
    normalize_volume_str(input).is_ok_and(|normalized| normalized == input)
}

/// True when two price strings denote the same cents value after
/// normalization, however differently they are formatted.
pub fn price_strs_equivalent(a: &str, b: &str) -> Result<bool, NormalizeError> {
    Ok(price_str_to_cents(a)? == price_str_to_cents(b)?)
}

/// True when two volume strings denote the same 1e-8 units after
/// normalization, however differently they are formatted.
pub fn volume_strs_equivalent(a: &str, b: &str) -> Result<bool, NormalizeError> {
    Ok(volume_str_to_units(a)? == volume_str_to_units(b)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_price_forms_to_two_decimals() {
        assert_eq!(normalize_price_str("67234.1"), Ok("67234.10".to_string()));
        assert_eq!(
            normalize_price_str("067234.100"),
            Ok("67234.10".to_string())
        );
        assert_eq!(normalize_price_str("+67234.10"), Ok("67234.10".to_string()));
        assert_eq!(normalize_price_str("  12  "), Ok("12.00".to_string()));
        assert_eq!(normalize_price_str(".5"), Ok("0.50".to_string()));
        assert_eq!(normalize_price_str("12."), Ok("12.00".to_string()));
        assert_eq!(normalize_price_str("0"), Ok("0.00".to_string()));
        assert_eq!(normalize_price_str("-0.00"), Ok("0.00".to_string()));
        assert_eq!(price_str_to_cents("67234.10"), Ok(6_723_410));
        assert_eq!(cents_to_price_str(6_723_410), "67234.10");
        assert_eq!(cents_to_price_str(5), "0.05");
        assert_eq!(cents_to_price_str(0), "0.00");
    }

    #[test]
    fn price_rounding_is_half_away_with_carry() {
        assert_eq!(normalize_price_str("1.234"), Ok("1.23".to_string()));
        assert_eq!(normalize_price_str("1.235"), Ok("1.24".to_string()));
        assert_eq!(normalize_price_str("1.2351"), Ok("1.24".to_string()));
        assert_eq!(normalize_price_str("9.999"), Ok("10.00".to_string()));
        assert_eq!(normalize_price_str("0.004"), Ok("0.00".to_string()));
        assert_eq!(normalize_price_str("0.005"), Ok("0.01".to_string()));
        assert_eq!(price_str_to_cents("67234.105"), Ok(6_723_411));
    }

    #[test]
    fn exact_mode_rejects_excess_but_not_trailing_zeros() {
        assert_eq!(
            normalize_price_str_exact("1.234"),
            Err(NormalizeError::ExcessPrecision)
        );
        assert_eq!(normalize_price_str_exact("1.230"), Ok("1.23".to_string()));
        assert_eq!(
            normalize_volume_str_exact("1.000000001"),
            Err(NormalizeError::ExcessPrecision)
        );
        assert_eq!(
            normalize_volume_str_exact("1.100000000"),
            Ok("1.10000000".to_string())
        );
    }

    #[test]
    fn price_cents_round_trip() {
        for cents in [0_i128, 1, 5, 99, 100, 6_723_410, 123_456_789_012_345] {
            let text = cents_to_price_str(cents);
            assert_eq!(price_str_to_cents(&text), Ok(cents));
            assert_eq!(price_str_to_cents_exact(&text), Ok(cents));
            assert_eq!(normalize_price_str(&text), Ok(text));
        }
        for raw in ["67234.1", "00012.340", "+7.5", ".05"] {
            let once = normalize_price_str(raw).unwrap_or_default();
            assert_eq!(normalize_price_str(&once), Ok(once));
        }
    }

    #[test]
    fn normalizes_volume_to_eight_decimals() {
        assert_eq!(normalize_volume_str("1.5"), Ok("1.50000000".to_string()));
        assert_eq!(normalize_volume_str("12"), Ok("12.00000000".to_string()));
        assert_eq!(
            normalize_volume_str("0.00000001"),
            Ok("0.00000001".to_string())
        );
        assert_eq!(normalize_volume_str("0"), Ok("0.00000000".to_string()));
        assert_eq!(volume_str_to_units("1.5"), Ok(150_000_000));
        assert_eq!(units_to_volume_str(150_000_000), "1.50000000");
        assert_eq!(units_to_volume_str(1), "0.00000001");
        // Rounding past the eighth digit, including carry into the integer.
        assert_eq!(
            normalize_volume_str("1.000000004"),
            Ok("1.00000000".to_string())
        );
        assert_eq!(
            normalize_volume_str("1.000000005"),
            Ok("1.00000001".to_string())
        );
        assert_eq!(
            normalize_volume_str("0.999999999"),
            Ok("1.00000000".to_string())
        );
    }

    #[test]
    fn volume_units_round_trip() {
        for units in [0_i128, 1, 99, 150_000_000, 98_765_432_109_876_543] {
            let text = units_to_volume_str(units);
            assert_eq!(volume_str_to_units(&text), Ok(units));
            assert_eq!(volume_str_to_units_exact(&text), Ok(units));
            assert_eq!(normalize_volume_str(&text), Ok(text));
        }
        for raw in ["1.5", "0002.2500", "+3", ".125"] {
            let once = normalize_volume_str(raw).unwrap_or_default();
            assert_eq!(normalize_volume_str(&once), Ok(once));
        }
    }

    #[test]
    fn canonical_checks_and_equivalence() {
        assert!(is_canonical_price_str("67234.10"));
        assert!(is_canonical_price_str("0.05"));
        assert!(!is_canonical_price_str("67234.1"));
        assert!(!is_canonical_price_str("067234.10"));
        assert!(!is_canonical_price_str("+67234.10"));
        assert!(!is_canonical_price_str(" 67234.10"));
        assert!(!is_canonical_price_str("nope"));

        assert!(is_canonical_volume_str("1.50000000"));
        assert!(!is_canonical_volume_str("1.5"));
        assert!(!is_canonical_volume_str("01.50000000"));

        assert_eq!(price_strs_equivalent("12.3", "012.30"), Ok(true));
        assert_eq!(price_strs_equivalent("12.3", "12.31"), Ok(false));
        assert_eq!(volume_strs_equivalent("1.5", "1.50000000"), Ok(true));
        assert_eq!(volume_strs_equivalent("1.5", "1.50000001"), Ok(false));
        assert!(price_strs_equivalent("x", "1.00").is_err());
    }

    #[test]
    fn normalize_pair_returns_strings_and_units() {
        let pair = normalize_price_volume("67234.1", "1.5").unwrap_or(NormalizedPriceVolume {
            price: String::new(),
            price_cents: 0,
            volume: String::new(),
            volume_units: 0,
        });
        assert_eq!(pair.price, "67234.10");
        assert_eq!(pair.price_cents, 6_723_410);
        assert_eq!(pair.volume, "1.50000000");
        assert_eq!(pair.volume_units, 150_000_000);
        assert_eq!(
            normalize_price_volume("67234.10", "-1"),
            Err(NormalizeError::Negative)
        );
    }

    #[test]
    fn malformed_negative_and_overflow_are_rejected() {
        assert_eq!(normalize_price_str(""), Err(NormalizeError::Empty));
        assert_eq!(normalize_price_str("   "), Err(NormalizeError::Empty));
        assert_eq!(normalize_price_str("-"), Err(NormalizeError::MissingDigits));
        assert_eq!(normalize_price_str("."), Err(NormalizeError::MissingDigits));
        assert_eq!(
            normalize_price_str("1.2.3"),
            Err(NormalizeError::MultipleDecimalPoints)
        );
        assert_eq!(
            normalize_price_str("1,000.00"),
            Err(NormalizeError::InvalidCharacter(','))
        );
        assert_eq!(
            normalize_volume_str("1e3"),
            Err(NormalizeError::InvalidCharacter('e'))
        );
        assert_eq!(normalize_price_str("-1.00"), Err(NormalizeError::Negative));
        assert_eq!(normalize_volume_str("-0.5"), Err(NormalizeError::Negative));
        assert_eq!(
            normalize_price_str("999999999999999999999999999999999999999999"),
            Err(NormalizeError::Overflow)
        );
        assert_eq!(
            NormalizeError::Negative.to_string(),
            "price/volume must not be negative"
        );
    }
}
