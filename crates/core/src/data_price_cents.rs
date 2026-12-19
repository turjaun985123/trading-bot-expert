//! Exact decimal price parsing and formatting without floating point.
//!
//! Exchange-style price strings (for example `"67234.12000000"`) are parsed
//! into integers so downstream arithmetic never depends on binary floats:
//!
//! * **cents** — two fractional digits, e.g. `"12.34"` becomes `1234`;
//! * **scaled 1e8** — eight fractional digits, e.g. `"12.34"` becomes
//!   `1_234_000_000`.
//!
//! Parsing is strict: an optional leading `+`/`-`, ASCII digits, and at most
//! one decimal point. Surrounding whitespace is trimmed. Exponents, thousand
//! separators, underscores, and currency symbols are rejected. When the input
//! carries more fractional digits than the target scale, the caller picks a
//! [`RoundingMode`]; the default entry points reject the excess instead of
//! silently losing precision (trailing zeros beyond the scale are exact and
//! always accepted). All arithmetic is checked: out-of-range input yields
//! [`PriceParseError::Overflow`] rather than wrapping or panicking.
//!
//! This module is pure logic: no I/O, no network, no credentials.

use std::fmt;
use std::str::FromStr;

/// Fractional digits in a cents value.
pub const CENTS_FRACTIONAL_DIGITS: u32 = 2;

/// Fractional digits in a scaled-1e8 value.
pub const SCALED_1E8_FRACTIONAL_DIGITS: u32 = 8;

/// Cents per whole unit.
pub const CENTS_PER_UNIT: i64 = 100;

/// Scaled-1e8 units per whole unit.
pub const SCALED_1E8_PER_UNIT: i64 = 100_000_000;

/// Scaled-1e8 units per cent.
pub const SCALED_1E8_PER_CENT: i64 = 1_000_000;

/// Largest fractional-digit count the generic parser/formatter supports.
pub const MAX_FRACTIONAL_DIGITS: u32 = 18;

/// How to handle fractional digits beyond the target scale.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum RoundingMode {
    /// Reject inexact input with [`PriceParseError::ExcessPrecision`].
    #[default]
    Reject,
    /// Drop excess digits (round toward zero).
    Truncate,
    /// Round to nearest, ties away from zero.
    HalfUp,
    /// Round to nearest, ties to the even last kept digit (banker's).
    HalfEven,
}

/// Why a price string could not be parsed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PriceParseError {
    /// Input was empty or only whitespace.
    Empty,
    /// Input had a sign and/or decimal point but no digits, e.g. `"-"` or `"."`.
    MissingDigits,
    /// Input contained a character other than digits, one `.`, or a sign.
    InvalidCharacter(char),
    /// Input contained more than one decimal point.
    MultipleDecimalPoints,
    /// Input had non-zero digits beyond the target scale in `Reject` mode.
    ExcessPrecision,
    /// The value does not fit in an `i64` at the target scale.
    Overflow,
    /// Requested fractional-digit count exceeds [`MAX_FRACTIONAL_DIGITS`].
    InvalidScale(u32),
}

impl fmt::Display for PriceParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => write!(f, "price string is empty"),
            Self::MissingDigits => write!(f, "price string has no digits"),
            Self::InvalidCharacter(c) => write!(f, "invalid character in price: {c:?}"),
            Self::MultipleDecimalPoints => write!(f, "price string has multiple decimal points"),
            Self::ExcessPrecision => write!(f, "price has non-zero digits beyond the target scale"),
            Self::Overflow => write!(f, "price is out of range for i64 at this scale"),
            Self::InvalidScale(digits) => write!(f, "unsupported fractional digit count: {digits}"),
        }
    }
}

impl std::error::Error for PriceParseError {}

/// A price parsed into both supported integer representations.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct PriceParts {
    /// Value in cents (two fractional digits).
    pub cents: i64,
    /// Value scaled by 1e8 (eight fractional digits).
    pub scaled_1e8: i64,
}

/// A price stored canonically as a scaled-1e8 integer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct Price {
    /// Value scaled by 1e8, e.g. `1_234_000_000` for `12.34`.
    pub scaled_1e8: i64,
}

impl Price {
    /// Wraps a raw scaled-1e8 value.
    pub fn new(scaled_1e8: i64) -> Self {
        Self { scaled_1e8 }
    }

    /// Builds a price from cents; `None` if the scaled value overflows.
    pub fn from_cents(cents: i64) -> Option<Self> {
        cents_to_scaled_1e8(cents).map(Self::new)
    }

    /// Parses a price string exactly at 1e8 scale (excess digits rejected).
    pub fn parse(input: &str) -> Result<Self, PriceParseError> {
        parse_price_to_scaled_1e8(input).map(Self::new)
    }

    /// Parses a price string at 1e8 scale with an explicit rounding mode.
    pub fn parse_with(input: &str, rounding: RoundingMode) -> Result<Self, PriceParseError> {
        parse_price_to_scaled_1e8_with(input, rounding).map(Self::new)
    }

    /// Converts to cents; `None` only when `Reject` meets an inexact value.
    pub fn to_cents(&self, rounding: RoundingMode) -> Option<i64> {
        scaled_1e8_to_cents(self.scaled_1e8, rounding)
    }

    /// Converts to cents rounding half away from zero.
    pub fn to_cents_rounded(&self) -> i64 {
        scaled_1e8_to_cents(self.scaled_1e8, RoundingMode::HalfUp).unwrap_or(0)
    }

    /// True when the price is exactly zero.
    pub fn is_zero(&self) -> bool {
        self.scaled_1e8 == 0
    }

    /// True when the price is greater than zero.
    pub fn is_positive(&self) -> bool {
        self.scaled_1e8 > 0
    }

    /// True when the price is less than zero.
    pub fn is_negative(&self) -> bool {
        self.scaled_1e8 < 0
    }

    /// Checked addition; `None` on overflow.
    pub fn checked_add(&self, other: Self) -> Option<Self> {
        self.scaled_1e8.checked_add(other.scaled_1e8).map(Self::new)
    }

    /// Checked subtraction; `None` on overflow.
    pub fn checked_sub(&self, other: Self) -> Option<Self> {
        self.scaled_1e8.checked_sub(other.scaled_1e8).map(Self::new)
    }

    /// Formats with exactly eight fractional digits, e.g. `"12.34000000"`.
    pub fn format_fixed(&self) -> String {
        format_scaled_1e8(self.scaled_1e8)
    }

    /// Formats dropping trailing fractional zeros, e.g. `"12.34"`.
    pub fn format_trimmed(&self) -> String {
        format_scaled_1e8_trimmed(self.scaled_1e8)
    }

    /// Formats as cents with two fractional digits, rounding half away
    /// from zero, e.g. `"12.34"`.
    pub fn format_cents(&self) -> String {
        format_cents(self.to_cents_rounded())
    }
}

impl fmt::Display for Price {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.format_trimmed())
    }
}

impl FromStr for Price {
    type Err = PriceParseError;

    fn from_str(input: &str) -> Result<Self, Self::Err> {
        Self::parse(input)
    }
}

/// Parses a decimal string into an integer scaled by `10^fractional_digits`.
///
/// Accepts an optional leading `+`/`-`, forms like `"12"`, `"12.34"`,
/// `".5"`, and `"12."`, and trims surrounding whitespace. Excess fractional
/// digits are handled per `rounding`; excess trailing zeros are exact and
/// accepted in every mode. `fractional_digits` must not exceed
/// [`MAX_FRACTIONAL_DIGITS`].
pub fn parse_decimal_scaled(
    input: &str,
    fractional_digits: u32,
    rounding: RoundingMode,
) -> Result<i64, PriceParseError> {
    if fractional_digits > MAX_FRACTIONAL_DIGITS {
        return Err(PriceParseError::InvalidScale(fractional_digits));
    }
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err(PriceParseError::Empty);
    }
    let (negative, rest) = match trimmed.strip_prefix('-') {
        Some(stripped) => (true, stripped),
        None => (false, trimmed.strip_prefix('+').unwrap_or(trimmed)),
    };
    if rest.is_empty() {
        return Err(PriceParseError::MissingDigits);
    }
    if rest.matches('.').count() > 1 {
        return Err(PriceParseError::MultipleDecimalPoints);
    }
    let (int_part, frac_part) = match rest.split_once('.') {
        Some((int_part, frac_part)) => (int_part, frac_part),
        None => (rest, ""),
    };
    if int_part.is_empty() && frac_part.is_empty() {
        return Err(PriceParseError::MissingDigits);
    }
    for c in int_part.chars().chain(frac_part.chars()) {
        if !c.is_ascii_digit() {
            return Err(PriceParseError::InvalidCharacter(c));
        }
    }

    let mut int_value: i128 = 0;
    for c in int_part.chars() {
        let digit = i128::from(c.to_digit(10).unwrap_or(0));
        int_value = int_value
            .checked_mul(10)
            .and_then(|value| value.checked_add(digit))
            .ok_or(PriceParseError::Overflow)?;
    }

    let mut kept_value: i128 = 0;
    let mut kept_count: u32 = 0;
    for c in frac_part.chars().take(fractional_digits as usize) {
        kept_value = kept_value * 10 + i128::from(c.to_digit(10).unwrap_or(0));
        kept_count += 1;
    }
    while kept_count < fractional_digits {
        kept_value *= 10;
        kept_count += 1;
    }

    let mut excess = frac_part.chars().skip(fractional_digits as usize);
    let first_excess = excess.next();
    let rest_nonzero = excess.any(|c| c != '0');
    let excess_nonzero = match first_excess {
        Some(c) => c != '0' || rest_nonzero,
        None => false,
    };
    if excess_nonzero && rounding == RoundingMode::Reject {
        return Err(PriceParseError::ExcessPrecision);
    }

    let scale = 10_i128.pow(fractional_digits);
    let mut magnitude = int_value
        .checked_mul(scale)
        .and_then(|value| value.checked_add(kept_value))
        .ok_or(PriceParseError::Overflow)?;

    let first_excess_digit = first_excess.and_then(|c| c.to_digit(10)).unwrap_or(0);
    let increment = match rounding {
        RoundingMode::Reject | RoundingMode::Truncate => false,
        RoundingMode::HalfUp => first_excess_digit >= 5,
        RoundingMode::HalfEven => {
            if first_excess_digit > 5 {
                true
            } else if first_excess_digit < 5 {
                false
            } else {
                rest_nonzero || magnitude % 2 != 0
            }
        }
    };
    if increment {
        magnitude = magnitude.checked_add(1).ok_or(PriceParseError::Overflow)?;
    }

    if negative {
        if magnitude == i128::from(i64::MAX) + 1 {
            Ok(i64::MIN)
        } else if magnitude <= i128::from(i64::MAX) {
            Ok(-(magnitude as i64))
        } else {
            Err(PriceParseError::Overflow)
        }
    } else if magnitude <= i128::from(i64::MAX) {
        Ok(magnitude as i64)
    } else {
        Err(PriceParseError::Overflow)
    }
}

/// Parses a price string to cents, rejecting non-zero digits past the
/// second fractional place.
pub fn parse_price_to_cents(input: &str) -> Result<i64, PriceParseError> {
    parse_price_to_cents_with(input, RoundingMode::Reject)
}

/// Parses a price string to cents with an explicit rounding mode.
pub fn parse_price_to_cents_with(
    input: &str,
    rounding: RoundingMode,
) -> Result<i64, PriceParseError> {
    parse_decimal_scaled(input, CENTS_FRACTIONAL_DIGITS, rounding)
}

/// Parses a price string to a scaled-1e8 integer, rejecting non-zero
/// digits past the eighth fractional place.
pub fn parse_price_to_scaled_1e8(input: &str) -> Result<i64, PriceParseError> {
    parse_price_to_scaled_1e8_with(input, RoundingMode::Reject)
}

/// Parses a price string to a scaled-1e8 integer with a rounding mode.
pub fn parse_price_to_scaled_1e8_with(
    input: &str,
    rounding: RoundingMode,
) -> Result<i64, PriceParseError> {
    parse_decimal_scaled(input, SCALED_1E8_FRACTIONAL_DIGITS, rounding)
}

/// Parses a price string into both cents and scaled-1e8 form.
///
/// Both representations use the same rounding mode, so in `Reject` mode a
/// value with more than two non-zero fractional digits fails here even
/// though it would fit exactly at 1e8 scale; use
/// [`parse_price_to_scaled_1e8`] alone for such input.
pub fn parse_price_parts(
    input: &str,
    rounding: RoundingMode,
) -> Result<PriceParts, PriceParseError> {
    Ok(PriceParts {
        cents: parse_price_to_cents_with(input, rounding)?,
        scaled_1e8: parse_price_to_scaled_1e8_with(input, rounding)?,
    })
}

/// True when the string parses exactly at 1e8 scale.
pub fn is_parseable_price(input: &str) -> bool {
    parse_price_to_scaled_1e8(input).is_ok()
}

/// Converts cents to scaled-1e8; `None` on overflow.
pub fn cents_to_scaled_1e8(cents: i64) -> Option<i64> {
    cents.checked_mul(SCALED_1E8_PER_CENT)
}

/// Converts scaled-1e8 to cents; `None` only when `Reject` meets an
/// inexact value.
pub fn scaled_1e8_to_cents(scaled_1e8: i64, rounding: RoundingMode) -> Option<i64> {
    let quotient = scaled_1e8 / SCALED_1E8_PER_CENT;
    let remainder = scaled_1e8 % SCALED_1E8_PER_CENT;
    if remainder == 0 {
        return Some(quotient);
    }
    let doubled = remainder.unsigned_abs() * 2;
    let divisor = SCALED_1E8_PER_CENT.unsigned_abs();
    let increment = match rounding {
        RoundingMode::Reject => return None,
        RoundingMode::Truncate => false,
        RoundingMode::HalfUp => doubled >= divisor,
        RoundingMode::HalfEven => doubled > divisor || (doubled == divisor && quotient % 2 != 0),
    };
    if increment {
        Some(quotient + if scaled_1e8 < 0 { -1 } else { 1 })
    } else {
        Some(quotient)
    }
}

/// Formats a scaled integer with exactly `fractional_digits` fractional
/// digits (clamped to [`MAX_FRACTIONAL_DIGITS`]), e.g. `(1234, 2)` becomes
/// `"12.34"` and `(-5, 2)` becomes `"-0.05"`.
pub fn format_scaled_value(value: i64, fractional_digits: u32) -> String {
    let digits = fractional_digits.min(MAX_FRACTIONAL_DIGITS);
    if digits == 0 {
        return value.to_string();
    }
    let divisor = 10_u128.pow(digits);
    let magnitude = (value as i128).unsigned_abs();
    let int_part = magnitude / divisor;
    let frac_part = magnitude % divisor;
    let sign = if value < 0 { "-" } else { "" };
    let frac_text = frac_part.to_string();
    let padding = "0".repeat((digits as usize).saturating_sub(frac_text.len()));
    format!("{sign}{int_part}.{padding}{frac_text}")
}

/// Like [`format_scaled_value`], but drops trailing fractional zeros and a
/// bare decimal point, e.g. `"12.34000000"` becomes `"12.34"` and a whole
/// value becomes `"12"`.
pub fn format_scaled_value_trimmed(value: i64, fractional_digits: u32) -> String {
    let mut text = format_scaled_value(value, fractional_digits);
    if text.contains('.') {
        while text.ends_with('0') {
            text.pop();
        }
        if text.ends_with('.') {
            text.pop();
        }
    }
    if text == "-0" {
        "0".to_string()
    } else {
        text
    }
}

/// Formats cents with exactly two fractional digits, e.g. `"-1.23"`.
pub fn format_cents(cents: i64) -> String {
    format_scaled_value(cents, CENTS_FRACTIONAL_DIGITS)
}

/// Formats a scaled-1e8 value with exactly eight fractional digits.
pub fn format_scaled_1e8(scaled_1e8: i64) -> String {
    format_scaled_value(scaled_1e8, SCALED_1E8_FRACTIONAL_DIGITS)
}

/// Formats a scaled-1e8 value dropping trailing fractional zeros.
pub fn format_scaled_1e8_trimmed(scaled_1e8: i64) -> String {
    format_scaled_value_trimmed(scaled_1e8, SCALED_1E8_FRACTIONAL_DIGITS)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_whole_and_decimal_prices_to_cents() {
        assert_eq!(parse_price_to_cents("12"), Ok(1200));
        assert_eq!(parse_price_to_cents("12.34"), Ok(1234));
        assert_eq!(parse_price_to_cents("0.05"), Ok(5));
        assert_eq!(parse_price_to_cents("-1.23"), Ok(-123));
        assert_eq!(parse_price_to_cents("+7.5"), Ok(750));
        assert_eq!(parse_price_to_cents("  67234.12  "), Ok(6_723_412));
    }

    #[test]
    fn parses_to_scaled_1e8() {
        assert_eq!(parse_price_to_scaled_1e8("12.34"), Ok(1_234_000_000));
        assert_eq!(
            parse_price_to_scaled_1e8("67234.12000000"),
            Ok(6_723_412_000_000)
        );
        assert_eq!(parse_price_to_scaled_1e8("0.00000001"), Ok(1));
        assert_eq!(parse_price_to_scaled_1e8("-0.00000001"), Ok(-1));
        assert_eq!(parse_price_to_scaled_1e8("0"), Ok(0));
    }

    #[test]
    fn accepts_leading_zeros_and_partial_forms() {
        assert_eq!(parse_price_to_cents("00012.340"), Ok(1234));
        assert_eq!(parse_price_to_cents(".5"), Ok(50));
        assert_eq!(parse_price_to_cents("12."), Ok(1200));
        assert_eq!(parse_price_to_cents("-0.00"), Ok(0));
        assert_eq!(parse_price_to_scaled_1e8("000.100000000"), Ok(10_000_000));
    }

    #[test]
    fn reject_mode_refuses_excess_precision_but_not_trailing_zeros() {
        assert_eq!(
            parse_price_to_cents("1.234"),
            Err(PriceParseError::ExcessPrecision)
        );
        assert_eq!(parse_price_to_cents("1.230"), Ok(123));
        assert_eq!(
            parse_price_to_scaled_1e8("1.000000001"),
            Err(PriceParseError::ExcessPrecision)
        );
        assert_eq!(parse_price_to_scaled_1e8("1.100000000"), Ok(110_000_000));
    }

    #[test]
    fn rounding_modes_behave_on_ties_and_negatives() {
        assert_eq!(
            parse_price_to_cents_with("1.239", RoundingMode::Truncate),
            Ok(123)
        );
        assert_eq!(
            parse_price_to_cents_with("-1.239", RoundingMode::Truncate),
            Ok(-123)
        );
        assert_eq!(
            parse_price_to_cents_with("1.235", RoundingMode::HalfUp),
            Ok(124)
        );
        assert_eq!(
            parse_price_to_cents_with("-1.235", RoundingMode::HalfUp),
            Ok(-124)
        );
        assert_eq!(
            parse_price_to_cents_with("1.234", RoundingMode::HalfUp),
            Ok(123)
        );
        // Half-even: 1.225 ties to even 122, 1.235 ties to even 124.
        assert_eq!(
            parse_price_to_cents_with("1.225", RoundingMode::HalfEven),
            Ok(122)
        );
        assert_eq!(
            parse_price_to_cents_with("1.235", RoundingMode::HalfEven),
            Ok(124)
        );
        assert_eq!(
            parse_price_to_cents_with("1.2251", RoundingMode::HalfEven),
            Ok(123)
        );
        // Rounding can carry into the integer part.
        assert_eq!(
            parse_price_to_cents_with("9.999", RoundingMode::HalfUp),
            Ok(1000)
        );
    }

    #[test]
    fn malformed_input_is_rejected_without_panicking() {
        assert_eq!(parse_price_to_cents(""), Err(PriceParseError::Empty));
        assert_eq!(parse_price_to_cents("   "), Err(PriceParseError::Empty));
        assert_eq!(
            parse_price_to_cents("-"),
            Err(PriceParseError::MissingDigits)
        );
        assert_eq!(
            parse_price_to_cents("."),
            Err(PriceParseError::MissingDigits)
        );
        assert_eq!(
            parse_price_to_cents("1.2.3"),
            Err(PriceParseError::MultipleDecimalPoints)
        );
        assert_eq!(
            parse_price_to_cents("12a"),
            Err(PriceParseError::InvalidCharacter('a'))
        );
        assert_eq!(
            parse_price_to_cents("1,000.00"),
            Err(PriceParseError::InvalidCharacter(','))
        );
        assert_eq!(
            parse_price_to_cents("1e3"),
            Err(PriceParseError::InvalidCharacter('e'))
        );
        assert_eq!(
            parse_price_to_cents("--1"),
            Err(PriceParseError::InvalidCharacter('-'))
        );
        assert!(!is_parseable_price("nope"));
        assert!(is_parseable_price("123.456"));
    }

    #[test]
    fn overflow_is_reported_not_wrapped() {
        assert_eq!(
            parse_price_to_cents("99999999999999999999999"),
            Err(PriceParseError::Overflow)
        );
        assert_eq!(
            parse_price_to_scaled_1e8("92233720368.54775807"),
            Ok(i64::MAX)
        );
        assert_eq!(
            parse_price_to_scaled_1e8("92233720368.54775808"),
            Err(PriceParseError::Overflow)
        );
        assert_eq!(
            parse_price_to_scaled_1e8("-92233720368.54775808"),
            Ok(i64::MIN)
        );
        assert_eq!(
            parse_decimal_scaled("1.5", MAX_FRACTIONAL_DIGITS + 1, RoundingMode::Reject),
            Err(PriceParseError::InvalidScale(MAX_FRACTIONAL_DIGITS + 1))
        );
    }

    #[test]
    fn formats_cents_and_scaled_values() {
        assert_eq!(format_cents(1234), "12.34");
        assert_eq!(format_cents(-123), "-1.23");
        assert_eq!(format_cents(5), "0.05");
        assert_eq!(format_cents(-5), "-0.05");
        assert_eq!(format_cents(0), "0.00");
        assert_eq!(format_cents(i64::MIN), "-92233720368547758.08");
        assert_eq!(format_scaled_1e8(1_234_000_000), "12.34000000");
        assert_eq!(format_scaled_1e8(1), "0.00000001");
        assert_eq!(format_scaled_1e8(-1), "-0.00000001");
        assert_eq!(format_scaled_1e8_trimmed(1_234_000_000), "12.34");
        assert_eq!(format_scaled_1e8_trimmed(1_200_000_000), "12");
        assert_eq!(format_scaled_1e8_trimmed(0), "0");
        assert_eq!(format_scaled_value(42, 0), "42");
    }

    #[test]
    fn round_trips_through_strings() {
        for cents in [0_i64, 1, -1, 99, 123_456, -6_723_412] {
            assert_eq!(parse_price_to_cents(&format_cents(cents)), Ok(cents));
        }
        for scaled in [0_i64, 1, -1, 1_234_567_891, -6_723_412_000_000] {
            assert_eq!(
                parse_price_to_scaled_1e8(&format_scaled_1e8(scaled)),
                Ok(scaled)
            );
            assert_eq!(
                parse_price_to_scaled_1e8(&format_scaled_1e8_trimmed(scaled)),
                Ok(scaled)
            );
        }
    }

    #[test]
    fn converts_between_cents_and_scaled() {
        assert_eq!(cents_to_scaled_1e8(1234), Some(1_234_000_000));
        assert_eq!(cents_to_scaled_1e8(i64::MAX), None);
        assert_eq!(
            scaled_1e8_to_cents(1_234_000_000, RoundingMode::Reject),
            Some(1234)
        );
        assert_eq!(
            scaled_1e8_to_cents(1_234_500_000, RoundingMode::Reject),
            None
        );
        assert_eq!(
            scaled_1e8_to_cents(1_234_500_000, RoundingMode::HalfUp),
            Some(1235)
        );
        assert_eq!(
            scaled_1e8_to_cents(-1_234_500_000, RoundingMode::HalfUp),
            Some(-1235)
        );
        assert_eq!(
            scaled_1e8_to_cents(122_500_000, RoundingMode::HalfEven),
            Some(122)
        );
        assert_eq!(
            scaled_1e8_to_cents(123_999_999, RoundingMode::Truncate),
            Some(123)
        );
    }

    #[test]
    fn price_parts_and_price_struct_agree() {
        let parts = parse_price_parts("12.34", RoundingMode::Reject);
        assert_eq!(
            parts,
            Ok(PriceParts {
                cents: 1234,
                scaled_1e8: 1_234_000_000
            })
        );
        assert_eq!(
            parse_price_parts("12.345", RoundingMode::Reject),
            Err(PriceParseError::ExcessPrecision)
        );

        let price = Price::parse("67234.12").unwrap_or_default();
        assert_eq!(price.scaled_1e8, 6_723_412_000_000);
        assert_eq!(price.to_cents(RoundingMode::Reject), Some(6_723_412));
        assert_eq!(price.to_cents_rounded(), 6_723_412);
        assert_eq!(price.format_fixed(), "67234.12000000");
        assert_eq!(price.format_trimmed(), "67234.12");
        assert_eq!(price.format_cents(), "67234.12");
        assert_eq!(price.to_string(), "67234.12");
        assert!(price.is_positive());
        assert!(!price.is_zero());
        assert!(!price.is_negative());
        assert_eq!(Price::from_cents(1234), Some(Price::new(1_234_000_000)));
        assert_eq!("12.34".parse::<Price>(), Ok(Price::new(1_234_000_000)));
        assert_eq!(Price::new(i64::MAX).checked_add(Price::new(1)), None);
        assert_eq!(
            Price::new(5).checked_sub(Price::new(8)),
            Some(Price::new(-3))
        );
    }

    #[test]
    fn error_messages_are_human_readable() {
        assert_eq!(PriceParseError::Empty.to_string(), "price string is empty");
        assert_eq!(
            PriceParseError::InvalidCharacter('x').to_string(),
            "invalid character in price: 'x'"
        );
        assert_eq!(
            PriceParseError::InvalidScale(99).to_string(),
            "unsupported fractional digit count: 99"
        );
    }
}
