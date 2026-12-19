//! Property-style tests and invariants for exact decimal arithmetic.
//!
//! [`Decimal`] is a fixed-point value with [`SCALE`] fractional decimal
//! digits, backed by an `i128` count of the smallest representable unit.
//! Addition, subtraction, negation, and ordering are exact. Multiplication
//! and division truncate toward zero at the fixed scale, and every
//! operation that can overflow is `checked_*`, returning `None` instead of
//! wrapping or panicking.
//!
//! The module also provides a tiny deterministic generator
//! ([`DeterministicRng`]) and reusable invariant predicates so tests can
//! exercise algebraic laws (commutativity, associativity, identity,
//! inverse, distributivity on exactly representable inputs, ordering
//! consistency, and parse/format round-tripping) over many generated
//! values without any external property-testing crate. Everything here is
//! market-agnostic and uses only the standard library.

use std::fmt;
use std::str::FromStr;

/// Number of fractional decimal digits held by [`Decimal`].
pub const SCALE: u32 = 8;

/// Number of smallest units in one whole unit (`10^SCALE`).
pub const FACTOR: i128 = 100_000_000;

/// An exact fixed-point decimal with [`SCALE`] fractional digits.
///
/// The represented value is `units / FACTOR`. Equality and ordering on
/// `units` therefore match equality and ordering on the represented
/// values, because every value shares the same scale.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Decimal {
    /// Count of smallest units; the value is `units / FACTOR`.
    pub units: i128,
}

/// Error returned when a string is not a valid exact [`Decimal`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct DecimalParseError;

impl fmt::Display for DecimalParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("invalid decimal literal")
    }
}

impl std::error::Error for DecimalParseError {}

impl Decimal {
    /// The additive identity, `0`.
    pub const fn zero() -> Self {
        Self { units: 0 }
    }

    /// The multiplicative identity, `1`.
    pub const fn one() -> Self {
        Self { units: FACTOR }
    }

    /// Builds a value directly from a count of smallest units.
    pub const fn from_units(units: i128) -> Self {
        Self { units }
    }

    /// Returns the count of smallest units backing this value.
    pub const fn units(self) -> i128 {
        self.units
    }

    /// Builds a value from a whole number, or `None` on overflow.
    pub fn from_int(value: i64) -> Option<Self> {
        (value as i128).checked_mul(FACTOR).map(Self::from_units)
    }

    /// Parses an exact decimal literal such as `"-12.3400"` or `".5"`.
    ///
    /// Returns `None` for empty or malformed input, for more than
    /// [`SCALE`] fractional digits (which could not be represented
    /// exactly), and on overflow. Surrounding whitespace is rejected.
    pub fn parse_exact(input: &str) -> Option<Self> {
        if input.is_empty() {
            return None;
        }
        let (negative, rest) = if let Some(stripped) = input.strip_prefix('-') {
            (true, stripped)
        } else if let Some(stripped) = input.strip_prefix('+') {
            (false, stripped)
        } else {
            (false, input)
        };
        if rest.is_empty() {
            return None;
        }
        let mut parts = rest.split('.');
        let int_part = parts.next()?;
        let frac_part = parts.next().unwrap_or("");
        if parts.next().is_some() {
            return None;
        }
        if int_part.is_empty() && frac_part.is_empty() {
            return None;
        }
        if frac_part.len() > SCALE as usize {
            return None;
        }
        if !int_part.chars().all(|c| c.is_ascii_digit()) {
            return None;
        }
        if !frac_part.chars().all(|c| c.is_ascii_digit()) {
            return None;
        }
        let mut units: i128 = 0;
        for c in int_part.chars() {
            let digit = c.to_digit(10)? as i128;
            units = units.checked_mul(10)?.checked_add(digit)?;
        }
        units = units.checked_mul(FACTOR)?;
        let mut frac_value: i128 = 0;
        for c in frac_part.chars() {
            let digit = c.to_digit(10)? as i128;
            frac_value = frac_value.checked_mul(10)?.checked_add(digit)?;
        }
        for _ in frac_part.len()..SCALE as usize {
            frac_value = frac_value.checked_mul(10)?;
        }
        units = units.checked_add(frac_value)?;
        if negative {
            units = units.checked_neg()?;
        }
        Some(Self { units })
    }

    /// Returns `true` when this value is exactly zero.
    pub const fn is_zero(self) -> bool {
        self.units == 0
    }

    /// Returns `true` when this value is strictly positive.
    pub const fn is_positive(self) -> bool {
        self.units > 0
    }

    /// Returns `true` when this value is strictly negative.
    pub const fn is_negative(self) -> bool {
        self.units < 0
    }

    /// Returns `-1`, `0`, or `1` according to the sign of this value.
    pub const fn signum(self) -> i8 {
        if self.units > 0 {
            1
        } else if self.units < 0 {
            -1
        } else {
            0
        }
    }

    /// Exact addition, or `None` on overflow.
    pub fn checked_add(self, other: Self) -> Option<Self> {
        self.units.checked_add(other.units).map(Self::from_units)
    }

    /// Exact subtraction, or `None` on overflow.
    pub fn checked_sub(self, other: Self) -> Option<Self> {
        self.units.checked_sub(other.units).map(Self::from_units)
    }

    /// Exact negation, or `None` for the minimum representable value.
    pub fn checked_neg(self) -> Option<Self> {
        self.units.checked_neg().map(Self::from_units)
    }

    /// Exact absolute value, or `None` for the minimum value.
    pub fn checked_abs(self) -> Option<Self> {
        self.units.checked_abs().map(Self::from_units)
    }

    /// Multiplication truncated toward zero at the fixed scale.
    ///
    /// Returns `None` when the intermediate product overflows `i128`.
    /// The result is exact whenever the true product needs no more than
    /// [`SCALE`] fractional digits.
    pub fn checked_mul(self, other: Self) -> Option<Self> {
        self.units
            .checked_mul(other.units)
            .map(|product| Self::from_units(product / FACTOR))
    }

    /// Division truncated toward zero at the fixed scale.
    ///
    /// Returns `None` when `other` is zero or the scaled numerator
    /// overflows `i128`.
    pub fn checked_div(self, other: Self) -> Option<Self> {
        if other.is_zero() {
            return None;
        }
        self.units
            .checked_mul(FACTOR)
            .map(|scaled| Self::from_units(scaled / other.units))
    }

    /// Exact multiplication by a whole number, or `None` on overflow.
    pub fn checked_mul_int(self, factor: i64) -> Option<Self> {
        self.units
            .checked_mul(factor as i128)
            .map(Self::from_units)
    }

    /// Division by a whole number, truncated toward zero.
    ///
    /// Returns `None` when `divisor` is zero.
    pub fn checked_div_int(self, divisor: i64) -> Option<Self> {
        if divisor == 0 {
            return None;
        }
        Some(Self::from_units(self.units / divisor as i128))
    }
}

impl fmt::Display for Decimal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let sign = if self.units < 0 { "-" } else { "" };
        let magnitude = self.units.unsigned_abs();
        let factor = FACTOR as u128;
        let whole = magnitude / factor;
        let frac = magnitude % factor;
        if frac == 0 {
            return write!(f, "{sign}{whole}");
        }
        let mut frac_text = format!("{frac:08}");
        while frac_text.ends_with('0') {
            frac_text.pop();
        }
        write!(f, "{sign}{whole}.{frac_text}")
    }
}

impl FromStr for Decimal {
    type Err = DecimalParseError;

    fn from_str(input: &str) -> Result<Self, Self::Err> {
        Self::parse_exact(input).ok_or(DecimalParseError)
    }
}

/// A small deterministic xorshift generator for property-style tests.
///
/// The same seed always yields the same sequence, so a failing property
/// case is exactly reproducible. This is a test generator only; it makes
/// no cryptographic claims.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct DeterministicRng {
    /// Current generator state; never zero after construction.
    pub state: u64,
}

impl DeterministicRng {
    /// Creates a generator from `seed`; a zero seed is remapped so the
    /// generator cannot get stuck at zero.
    pub const fn new(seed: u64) -> Self {
        let state = match seed {
            0 => 0x9E37_79B9_7F4A_7C15,
            _ => seed,
        };
        Self { state }
    }

    /// Returns the next pseudo-random `u64` in the sequence.
    pub fn next_u64(&mut self) -> u64 {
        let mut x = self.state;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.state = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    /// Returns a value in `0..bound`, or `0` when `bound` is zero.
    pub fn next_bounded(&mut self, bound: u64) -> u64 {
        if bound == 0 {
            return 0;
        }
        self.next_u64() % bound
    }
}

/// Checks the additive laws for one generated triple.
///
/// Verifies commutativity, associativity, the zero identity, and the
/// additive inverse. Returns `false` if any required operation overflows,
/// so callers should generate bounded values.
pub fn addition_invariants_hold(a: Decimal, b: Decimal, c: Decimal) -> bool {
    let (Some(ab), Some(ba)) = (a.checked_add(b), b.checked_add(a)) else {
        return false;
    };
    if ab != ba {
        return false;
    }
    let (Some(ab_c), Some(bc)) = (ab.checked_add(c), b.checked_add(c)) else {
        return false;
    };
    let Some(a_bc) = a.checked_add(bc) else {
        return false;
    };
    if ab_c != a_bc {
        return false;
    }
    if a.checked_add(Decimal::zero()) != Some(a) {
        return false;
    }
    let Some(neg_a) = a.checked_neg() else {
        return false;
    };
    a.checked_add(neg_a) == Some(Decimal::zero())
        && a.checked_sub(a) == Some(Decimal::zero())
        && a.checked_sub(b) == b.checked_neg().and_then(|neg_b| a.checked_add(neg_b))
}

/// Checks the multiplicative laws that hold under truncation.
///
/// Verifies commutativity, the one identity, the zero annihilator, and
/// sign symmetry. Associativity and distributivity are deliberately not
/// claimed here: truncation can break them for arbitrary inputs, so the
/// tests assert those only on exactly representable values. Returns
/// `false` if any required operation overflows.
pub fn multiplication_invariants_hold(a: Decimal, b: Decimal) -> bool {
    let (Some(ab), Some(ba)) = (a.checked_mul(b), b.checked_mul(a)) else {
        return false;
    };
    if ab != ba {
        return false;
    }
    if a.checked_mul(Decimal::one()) != Some(a) {
        return false;
    }
    if a.checked_mul(Decimal::zero()) != Some(Decimal::zero()) {
        return false;
    }
    let (Some(neg_a), Some(neg_ab)) = (a.checked_neg(), ab.checked_neg()) else {
        return false;
    };
    neg_a.checked_mul(b) == Some(neg_ab)
}

/// Checks ordering consistency for one generated triple.
///
/// Verifies trichotomy, that `a <= b` exactly when `b >= a`, that the
/// sign of `a - b` agrees with the comparison, and that adding the same
/// value to both sides preserves order. Returns `false` on overflow.
pub fn ordering_invariants_hold(a: Decimal, b: Decimal, c: Decimal) -> bool {
    let relations = [a < b, a == b, a > b];
    if relations.iter().filter(|held| **held).count() != 1 {
        return false;
    }
    if (a <= b) != (b >= a) {
        return false;
    }
    let Some(diff) = a.checked_sub(b) else {
        return false;
    };
    if (diff.is_negative() != (a < b)) || (diff.is_zero() != (a == b)) {
        return false;
    }
    let (Some(a_c), Some(b_c)) = (a.checked_add(c), b.checked_add(c)) else {
        return false;
    };
    (a <= b) == (a_c <= b_c) && (a == b) == (a_c == b_c)
}

/// Checks that formatting then parsing reproduces `value` exactly.
pub fn roundtrip_holds(value: Decimal) -> bool {
    Decimal::parse_exact(&value.to_string()) == Some(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Generates a decimal whose units are `raw * step` with `raw` in
    /// `-magnitude..=magnitude`, keeping values bounded for exact laws.
    fn gen_decimal(rng: &mut DeterministicRng, magnitude: u64, step: i128) -> Decimal {
        let span = magnitude * 2 + 1;
        let raw = rng.next_bounded(span) as i128 - magnitude as i128;
        Decimal::from_units(raw * step)
    }

    #[test]
    fn addition_laws_hold_over_generated_values() {
        let mut rng = DeterministicRng::new(0x0123_4567_89AB_CDEF);
        for _ in 0..2_000 {
            let a = gen_decimal(&mut rng, 1_000_000, 1);
            let b = gen_decimal(&mut rng, 1_000_000, 1);
            let c = gen_decimal(&mut rng, 1_000_000, 1);
            assert!(addition_invariants_hold(a, b, c), "a={a} b={b} c={c}");
            let sum = a.checked_add(b).expect("bounded sum");
            assert_eq!(sum.checked_sub(b), Some(a));
            assert_eq!(sum.checked_sub(a), Some(b));
        }
        // Whole-number magnitudes exercise larger unit counts.
        for _ in 0..500 {
            let a = gen_decimal(&mut rng, 1_000, FACTOR);
            let b = gen_decimal(&mut rng, 1_000, FACTOR);
            let c = gen_decimal(&mut rng, 1_000, FACTOR);
            assert!(addition_invariants_hold(a, b, c), "a={a} b={b} c={c}");
        }
    }

    #[test]
    fn multiplication_laws_and_exact_distributivity_hold() {
        let mut rng = DeterministicRng::new(42);
        for _ in 0..2_000 {
            // Four fractional digits each: products and the distributive
            // expansion are exactly representable at scale 8.
            let a = gen_decimal(&mut rng, 10_000, 10_000);
            let b = gen_decimal(&mut rng, 10_000, 10_000);
            let c = gen_decimal(&mut rng, 10_000, 10_000);
            assert!(multiplication_invariants_hold(a, b), "a={a} b={b}");
            let lhs = b
                .checked_add(c)
                .and_then(|sum| a.checked_mul(sum))
                .expect("bounded distributive lhs");
            let rhs = a
                .checked_mul(b)
                .zip(a.checked_mul(c))
                .and_then(|(ab, ac)| ab.checked_add(ac))
                .expect("bounded distributive rhs");
            assert_eq!(lhs, rhs, "a={a} b={b} c={c}");
            if !a.is_zero() && !b.is_zero() {
                let product = a.checked_mul(b).expect("bounded product");
                assert_eq!(product.signum(), a.signum() * b.signum());
            }
        }
        // Associativity is exact for whole numbers.
        for _ in 0..500 {
            let a = gen_decimal(&mut rng, 50, FACTOR);
            let b = gen_decimal(&mut rng, 50, FACTOR);
            let c = gen_decimal(&mut rng, 50, FACTOR);
            let lhs = a
                .checked_mul(b)
                .and_then(|ab| ab.checked_mul(c))
                .expect("bounded lhs");
            let rhs = b
                .checked_mul(c)
                .and_then(|bc| a.checked_mul(bc))
                .expect("bounded rhs");
            assert_eq!(lhs, rhs, "a={a} b={b} c={c}");
        }
    }

    #[test]
    fn ordering_and_roundtrip_hold_over_generated_values() {
        let mut rng = DeterministicRng::new(0xDEAD_BEEF);
        for _ in 0..2_000 {
            let a = gen_decimal(&mut rng, 5_000_000, 7);
            let b = gen_decimal(&mut rng, 5_000_000, 7);
            let c = gen_decimal(&mut rng, 5_000_000, 7);
            assert!(ordering_invariants_hold(a, b, c), "a={a} b={b} c={c}");
            assert!(roundtrip_holds(a), "a={a}");
            let expected_abs_sign = if a.is_zero() { 0 } else { 1 };
            assert_eq!(a.checked_abs().map(|v| v.signum()), Some(expected_abs_sign));
            if let Some(neg) = a.checked_neg() {
                assert_eq!(neg.checked_neg(), Some(a));
                assert_eq!(neg.signum(), -a.signum());
            }
        }
        assert!(roundtrip_holds(Decimal::zero()));
        assert!(roundtrip_holds(Decimal::from_units(i128::MAX)));
        assert!(roundtrip_holds(Decimal::from_units(i128::MIN + 1)));
    }

    #[test]
    fn parse_and_display_are_exact() {
        let cases = [
            ("0", 0),
            ("-0", 0),
            ("1", FACTOR),
            ("+2.5", 250_000_000),
            (".5", 50_000_000),
            ("5.", 500_000_000),
            ("-12.3400", -1_234_000_000),
            ("0.00000001", 1),
            ("007.10", 710_000_000),
        ];
        for (text, units) in cases {
            assert_eq!(
                Decimal::parse_exact(text),
                Some(Decimal::from_units(units)),
                "input {text:?}"
            );
        }
        assert_eq!(Decimal::from_units(250_000_000).to_string(), "2.5");
        assert_eq!(Decimal::from_units(-1).to_string(), "-0.00000001");
        assert_eq!(Decimal::zero().to_string(), "0");
        let parsed: Decimal = "3.25".parse().expect("valid literal");
        assert_eq!(parsed.units(), 325_000_000);
    }

    #[test]
    fn parse_rejects_malformed_or_inexact_input() {
        let invalid = [
            "",
            "-",
            "+",
            ".",
            "-.",
            "abc",
            "1.2.3",
            "--1",
            " 1",
            "1 ",
            "1,000",
            "1e3",
            "0.000000001",
            "999999999999999999999999999999999999999999",
        ];
        for text in invalid {
            assert_eq!(Decimal::parse_exact(text), None, "input {text:?}");
            assert!(text.parse::<Decimal>().is_err(), "input {text:?}");
        }
    }

    #[test]
    fn checked_operations_report_overflow_and_zero_division() {
        let max = Decimal::from_units(i128::MAX);
        let min = Decimal::from_units(i128::MIN);
        assert_eq!(max.checked_add(Decimal::from_units(1)), None);
        assert_eq!(min.checked_sub(Decimal::from_units(1)), None);
        assert_eq!(min.checked_neg(), None);
        assert_eq!(min.checked_abs(), None);
        assert_eq!(max.checked_mul(Decimal::from_int(2).expect("two")), None);
        assert_eq!(max.checked_mul_int(2), None);
        assert_eq!(Decimal::one().checked_div(Decimal::zero()), None);
        assert_eq!(Decimal::one().checked_div_int(0), None);
        let expected_max = (i64::MAX as i128)
            .checked_mul(FACTOR)
            .map(Decimal::from_units);
        assert_eq!(Decimal::from_int(i64::MAX), expected_max);
    }

    #[test]
    fn division_inverts_exact_multiplication() {
        let mut rng = DeterministicRng::new(7);
        for _ in 0..1_000 {
            let a = gen_decimal(&mut rng, 10_000, 10_000);
            // Nonzero whole-number divisor keeps the quotient exact.
            let mut divisor = gen_decimal(&mut rng, 20, FACTOR);
            if divisor.is_zero() {
                divisor = Decimal::one();
            }
            let product = a.checked_mul(divisor).expect("bounded product");
            assert_eq!(product.checked_div(divisor), Some(a), "a={a}");
            let scaled = a.checked_mul_int(3).expect("bounded scale");
            assert_eq!(scaled.checked_div_int(3), Some(a), "a={a}");
        }
        // Truncation is toward zero, not toward negative infinity.
        let third = Decimal::one()
            .checked_div(Decimal::from_int(3).expect("three"))
            .expect("one third");
        assert_eq!(third.units(), 33_333_333);
        let neg_third = Decimal::from_int(-1)
            .expect("minus one")
            .checked_div(Decimal::from_int(3).expect("three"))
            .expect("negative one third");
        assert_eq!(neg_third.units(), -33_333_333);
    }

    #[test]
    fn rng_is_deterministic_and_handles_zero_inputs() {
        let mut first = DeterministicRng::new(1234);
        let mut second = DeterministicRng::new(1234);
        for _ in 0..100 {
            assert_eq!(first.next_u64(), second.next_u64());
        }
        let mut zero_seed = DeterministicRng::new(0);
        assert_ne!(zero_seed.next_u64(), 0);
        assert_eq!(zero_seed.next_bounded(0), 0);
        let mut bounded = DeterministicRng::new(99);
        for _ in 0..1_000 {
            assert!(bounded.next_bounded(10) < 10);
        }
    }
}
