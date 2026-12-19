//! Parser round-trip invariants, checked without external crates.
//!
//! Property-based testing normally needs a generator crate; this module
//! provides the same discipline with `std` only: a deterministic seeded
//! generator, small market-agnostic parsers (trading pair, timeframe,
//! fixed-point decimal, and `key=value` line), and invariant checkers.
//!
//! The invariants under test are:
//!
//! * **Round trip:** for every generated value `v`,
//!   `parse(format(v)) == v`, and re-formatting gives the same text.
//! * **Canonicalisation is idempotent:** for accepted text `x`,
//!   `format(parse(format(parse(x)))) == format(parse(x))`, so inputs
//!   such as ` btc/usdt `, `015m`, or `0012.3400` settle on one form.
//! * **Malformed input is rejected, never panics:** empty, short, and
//!   otherwise invalid inputs return a [`ParseError`].
//!
//! Decimals are fixed-point integers, not floats, so equality in these
//! invariants is exact. Nothing here touches the network, needs
//! credentials, or knows about any particular exchange.

use std::fmt;

/// Shortest accepted asset symbol, in characters.
pub const MIN_ASSET_LEN: usize = 2;

/// Longest accepted asset symbol, in characters.
pub const MAX_ASSET_LEN: usize = 10;

/// Largest accepted timeframe amount, as in `10000m`.
pub const MAX_TIMEFRAME_AMOUNT: u32 = 10_000;

/// Largest accepted number of fractional decimal digits.
pub const MAX_DECIMAL_SCALE: u32 = 8;

/// Longest accepted configuration key, in characters.
pub const MAX_KEY_LEN: usize = 32;

/// Asset symbols the pair generator draws from.
pub const GENERATOR_ASSETS: &[&str] = &[
    "BTC", "ETH", "SOL", "ADA", "XRP", "DOGE", "LINK", "AVAX", "USDT", "USDC", "EUR", "GBP",
];

/// Timeframe amounts the timeframe generator draws from.
pub const GENERATOR_AMOUNTS: &[u32] = &[1, 3, 5, 15, 30, 60, 240];

/// Configuration keys the key-value generator draws from.
pub const GENERATOR_KEYS: &[&str] = &[
    "mode",
    "symbol",
    "timeframe",
    "risk_pct",
    "paper_only",
    "venue",
];

/// Configuration values the key-value generator draws from. One value
/// deliberately contains `=` to prove only the first `=` separates.
pub const GENERATOR_VALUES: &[&str] = &[
    "paper", "testnet", "15m", "1", "true", "BTC/USDT", "a=b", "spot",
];

/// Pair inputs that must always be rejected.
pub const MALFORMED_PAIRS: &[&str] = &[
    "",
    "BTC",
    "BTC/",
    "/USDT",
    "BTC/BTC",
    "B/USDT",
    "BTC/USDT/ETH",
    "BTC/US DT",
    "BTC/USDT!",
];

/// Timeframe inputs that must always be rejected.
pub const MALFORMED_TIMEFRAMES: &[&str] =
    &["", "0m", "15", "m", "15x", "-5m", "1.5h", "10001m", "15 m"];

/// Decimal inputs that must always be rejected.
pub const MALFORMED_DECIMALS: &[&str] = &[
    "",
    ".",
    "-",
    "1.2.3",
    "abc",
    "1,000",
    "1e3",
    "--1",
    "0.000000001",
    "9999999999999999999999",
];

/// Key-value inputs that must always be rejected.
pub const MALFORMED_KEY_VALUES: &[&str] = &[
    "",
    "mode",
    "=paper",
    "mode=",
    "Mode=paper",
    "1mode=paper",
    "mo de=paper",
    "mode=pa\nper",
];

/// Deterministic xorshift64* generator for property-style tests.
///
/// The same seed always yields the same sequence, so a failing case is
/// reproducible. This is test-data generation only: it is not suitable
/// for cryptography, order placement, or any trading decision.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rng {
    /// Current generator state; never zero after construction.
    pub state: u64,
}

impl Rng {
    /// Creates a generator from `seed`. Seed zero is remapped to a
    /// fixed non-zero constant, because xorshift is stuck at zero.
    pub fn new(seed: u64) -> Self {
        let state = if seed == 0 {
            0x9E37_79B9_7F4A_7C15
        } else {
            seed
        };
        Self { state }
    }

    /// Returns the next pseudo-random `u64` in the sequence.
    pub fn next_u64(&mut self) -> u64 {
        let mut x = self.state;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.state = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    /// Returns a value in `0..bound`, or zero when `bound` is zero.
    ///
    /// Modulo reduction has a slight bias for bounds that do not
    /// divide 2^64; that is acceptable for generating test cases.
    pub fn next_below(&mut self, bound: u64) -> u64 {
        if bound == 0 {
            0
        } else {
            self.next_u64() % bound
        }
    }

    /// Returns a pseudo-random boolean.
    pub fn next_bool(&mut self) -> bool {
        self.next_below(2) == 0
    }

    /// Returns an index in `0..len`, or zero when `len` is zero.
    pub fn pick_index(&mut self, len: usize) -> usize {
        let bound = u64::try_from(len).unwrap_or(u64::MAX);
        usize::try_from(self.next_below(bound)).unwrap_or(0)
    }
}

/// Why an input could not be parsed. Parsers return this instead of
/// panicking, including on empty or very short input.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ParseError {
    /// The input was empty or only whitespace.
    Empty,
    /// A required separator (`/`, `=`, or a unit suffix) was absent.
    MissingSeparator,
    /// More than one separator was present.
    TooManySeparators,
    /// A character that is not allowed at that position was found.
    InvalidCharacter(char),
    /// An asset symbol was shorter than [`MIN_ASSET_LEN`].
    TooShort,
    /// An asset symbol was longer than [`MAX_ASSET_LEN`].
    TooLong,
    /// Base and quote assets were the same.
    SameAsset,
    /// A timeframe unit other than `m`, `h`, `d`, or `w` was used.
    InvalidUnit(char),
    /// A timeframe amount was zero.
    ZeroAmount,
    /// A timeframe amount exceeded [`MAX_TIMEFRAME_AMOUNT`].
    AmountTooLarge,
    /// A numeric value had no digits, as in `.` or `-`.
    MissingDigits,
    /// A decimal had more than [`MAX_DECIMAL_SCALE`] fractional digits.
    ScaleTooLarge,
    /// A numeric value did not fit in its integer representation.
    Overflow,
    /// A configuration key was malformed.
    InvalidKey,
    /// A configuration value was empty.
    EmptyValue,
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => write!(f, "input is empty"),
            Self::MissingSeparator => write!(f, "missing separator in input"),
            Self::TooManySeparators => write!(f, "too many separators in input"),
            Self::InvalidCharacter(c) => write!(f, "invalid character {c:?} in input"),
            Self::TooShort => write!(f, "asset symbol is too short"),
            Self::TooLong => write!(f, "asset symbol is too long"),
            Self::SameAsset => write!(f, "base and quote assets must differ"),
            Self::InvalidUnit(c) => write!(f, "invalid timeframe unit {c:?}; use m, h, d, or w"),
            Self::ZeroAmount => write!(f, "timeframe amount must not be zero"),
            Self::AmountTooLarge => {
                write!(f, "timeframe amount exceeds {MAX_TIMEFRAME_AMOUNT}")
            }
            Self::MissingDigits => write!(f, "numeric value has no digits"),
            Self::ScaleTooLarge => {
                write!(f, "decimal exceeds {MAX_DECIMAL_SCALE} fractional digits")
            }
            Self::Overflow => write!(f, "numeric value is too large"),
            Self::InvalidKey => write!(f, "invalid configuration key"),
            Self::EmptyValue => write!(f, "configuration value must not be empty"),
        }
    }
}

impl std::error::Error for ParseError {}

/// Normalises one asset symbol: trims, upper-cases, and validates that
/// it is [`MIN_ASSET_LEN`] to [`MAX_ASSET_LEN`] ASCII letters or digits
/// containing at least one letter.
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
    if trimmed.len() < MIN_ASSET_LEN {
        return Err(ParseError::TooShort);
    }
    if trimmed.len() > MAX_ASSET_LEN {
        return Err(ParseError::TooLong);
    }
    if !trimmed.chars().any(|c| c.is_ascii_alphabetic()) {
        let first = trimmed.chars().next().unwrap_or('?');
        return Err(ParseError::InvalidCharacter(first));
    }
    Ok(trimmed.to_ascii_uppercase())
}

/// A trading pair such as `BTC/USDT`, stored normalised to upper case.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Pair {
    /// The asset being traded, for example `BTC`.
    pub base: String,
    /// The asset the price is quoted in, for example `USDT`.
    pub quote: String,
}

impl Pair {
    /// Builds a pair from raw base and quote strings, normalising and
    /// validating both. Fails if either is malformed or both match.
    pub fn new(base: &str, quote: &str) -> Result<Self, ParseError> {
        let base = normalize_asset(base)?;
        let quote = normalize_asset(quote)?;
        if base == quote {
            return Err(ParseError::SameAsset);
        }
        Ok(Self { base, quote })
    }
}

impl fmt::Display for Pair {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}", self.base, self.quote)
    }
}

/// Parses a pair such as `BTC/USDT`. Surrounding whitespace is ignored
/// and the result is upper case, so ` btc/usdt ` canonicalises to
/// `BTC/USDT` and formatting the result re-parses to the same pair.
pub fn parse_pair(input: &str) -> Result<Pair, ParseError> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err(ParseError::Empty);
    }
    let Some((base, quote)) = trimmed.split_once('/') else {
        return Err(ParseError::MissingSeparator);
    };
    if quote.contains('/') {
        return Err(ParseError::TooManySeparators);
    }
    Pair::new(base, quote)
}

/// Unit part of a [`Timeframe`], written as `m`, `h`, `d`, or `w`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum TimeUnit {
    /// Minutes, suffix `m`.
    Minute,
    /// Hours, suffix `h`.
    Hour,
    /// Days, suffix `d`.
    Day,
    /// Weeks, suffix `w`.
    Week,
}

impl TimeUnit {
    /// The suffix character for this unit, as in `15m`.
    pub fn suffix(self) -> char {
        match self {
            Self::Minute => 'm',
            Self::Hour => 'h',
            Self::Day => 'd',
            Self::Week => 'w',
        }
    }

    /// How many minutes one unit of this kind contains.
    pub fn minutes_factor(self) -> u64 {
        match self {
            Self::Minute => 1,
            Self::Hour => 60,
            Self::Day => 1_440,
            Self::Week => 10_080,
        }
    }

    /// The unit for a suffix character, if it is a known suffix.
    pub fn from_suffix(c: char) -> Option<Self> {
        match c {
            'm' => Some(Self::Minute),
            'h' => Some(Self::Hour),
            'd' => Some(Self::Day),
            'w' => Some(Self::Week),
            _ => None,
        }
    }
}

/// A candle timeframe such as `15m`, `4h`, or `1d`.
///
/// The amount is kept exactly as written (after dropping leading
/// zeros), so `60m` stays `60m` rather than becoming `1h`; that is
/// what makes the format/parse round trip exact.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Timeframe {
    /// How many units, from 1 to [`MAX_TIMEFRAME_AMOUNT`].
    pub amount: u32,
    /// The unit the amount counts.
    pub unit: TimeUnit,
}

impl Timeframe {
    /// Builds a timeframe, rejecting a zero or oversized amount.
    pub fn new(amount: u32, unit: TimeUnit) -> Result<Self, ParseError> {
        if amount == 0 {
            return Err(ParseError::ZeroAmount);
        }
        if amount > MAX_TIMEFRAME_AMOUNT {
            return Err(ParseError::AmountTooLarge);
        }
        Ok(Self { amount, unit })
    }

    /// Total length in minutes, or `None` if it would overflow.
    pub fn total_minutes(&self) -> Option<u64> {
        u64::from(self.amount).checked_mul(self.unit.minutes_factor())
    }
}

impl fmt::Display for Timeframe {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}{}", self.amount, self.unit.suffix())
    }
}

/// Parses a timeframe such as `15m`. Leading zeros are dropped, so
/// `015m` canonicalises to `15m`; signs, fractions, and unknown units
/// are rejected.
pub fn parse_timeframe(input: &str) -> Result<Timeframe, ParseError> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err(ParseError::Empty);
    }
    let Some(unit_char) = trimmed.chars().next_back() else {
        return Err(ParseError::Empty);
    };
    let Some(unit) = TimeUnit::from_suffix(unit_char) else {
        return Err(ParseError::InvalidUnit(unit_char));
    };
    let digits = &trimmed[..trimmed.len() - unit_char.len_utf8()];
    if digits.is_empty() {
        return Err(ParseError::MissingDigits);
    }
    let mut amount: u32 = 0;
    for c in digits.chars() {
        if !c.is_ascii_digit() {
            return Err(ParseError::InvalidCharacter(c));
        }
        let digit = u32::from(c.to_digit(10).unwrap_or(0));
        let next = amount.checked_mul(10).and_then(|a| a.checked_add(digit));
        let Some(next) = next else {
            return Err(ParseError::Overflow);
        };
        amount = next;
    }
    Timeframe::new(amount, unit)
}

/// A fixed-point decimal: `scaled / 10^scale`, kept normalised.
///
/// Normalisation strips trailing fractional zeros and collapses any
/// zero to `scaled == 0, scale == 0`, so `1.20`, `1.2`, and `+1.200`
/// are the same value and format identically. Equality is exact
/// because no float is involved.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Decimal {
    /// Signed integer of all digits, for example `1234` for `12.34`.
    pub scaled: i64,
    /// Number of fractional digits, at most [`MAX_DECIMAL_SCALE`]
    /// for values built through [`Decimal::new`] or [`parse_decimal`].
    pub scale: u32,
}

impl Decimal {
    /// Builds a decimal from scaled digits, rejecting a scale above
    /// [`MAX_DECIMAL_SCALE`] and normalising trailing zeros away.
    pub fn new(scaled: i64, scale: u32) -> Result<Self, ParseError> {
        if scale > MAX_DECIMAL_SCALE {
            return Err(ParseError::ScaleTooLarge);
        }
        Ok(Self { scaled, scale }.normalized())
    }

    /// The same value with trailing fractional zeros removed and any
    /// zero collapsed to scale zero.
    pub fn normalized(&self) -> Self {
        if self.scaled == 0 {
            return Self {
                scaled: 0,
                scale: 0,
            };
        }
        let mut scaled = self.scaled;
        let mut scale = self.scale;
        while scale > 0 && scaled.is_multiple_of(10) {
            scaled /= 10;
            scale = scale.saturating_sub(1);
        }
        Self { scaled, scale }
    }

    /// Whether the value is exactly zero.
    pub fn is_zero(&self) -> bool {
        self.scaled == 0
    }

    /// Whether the value is strictly negative.
    pub fn is_negative(&self) -> bool {
        self.scaled < 0
    }
}

impl fmt::Display for Decimal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let value = self.normalized();
        // Clamp absurd scales from direct field construction so
        // formatting can never try to emit an unbounded run of zeros.
        let scale = usize::try_from(value.scale).unwrap_or(usize::MAX).min(64);
        if scale == 0 {
            return write!(f, "{}", value.scaled);
        }
        let sign = if value.scaled < 0 { "-" } else { "" };
        let digits = value.scaled.unsigned_abs().to_string();
        let width = scale.saturating_add(1);
        let padded = format!("{digits:0>width$}");
        let split = padded.len().saturating_sub(scale);
        let (int_part, frac_part) = padded.split_at(split);
        write!(f, "{sign}{int_part}.{frac_part}")
    }
}

/// Parses a fixed-point decimal such as `12.34`, `-0.001`, `.5`, or
/// `5.`. Leading zeros, a leading `+`, and trailing fractional zeros
/// are canonicalised away; exponents, thousands separators, a second
/// dot, and values that overflow `i64` are rejected. Arithmetic is
/// checked throughout, so long digit strings cannot overflow silently.
pub fn parse_decimal(input: &str) -> Result<Decimal, ParseError> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err(ParseError::Empty);
    }
    let (negative, unsigned) = if let Some(rest) = trimmed.strip_prefix('-') {
        (true, rest)
    } else if let Some(rest) = trimmed.strip_prefix('+') {
        (false, rest)
    } else {
        (false, trimmed)
    };
    let (int_part, frac_part) = match unsigned.split_once('.') {
        Some((int_part, frac_part)) => (int_part, frac_part),
        None => (unsigned, ""),
    };
    if frac_part.contains('.') {
        return Err(ParseError::InvalidCharacter('.'));
    }
    for c in int_part.chars().chain(frac_part.chars()) {
        if !c.is_ascii_digit() {
            return Err(ParseError::InvalidCharacter(c));
        }
    }
    if int_part.is_empty() && frac_part.is_empty() {
        return Err(ParseError::MissingDigits);
    }
    let frac_digits = frac_part.trim_end_matches('0');
    let scale = u32::try_from(frac_digits.len()).unwrap_or(u32::MAX);
    if scale > MAX_DECIMAL_SCALE {
        return Err(ParseError::ScaleTooLarge);
    }
    let mut magnitude: i128 = 0;
    for c in int_part.chars().chain(frac_digits.chars()) {
        let digit = i128::from(c.to_digit(10).unwrap_or(0));
        let next = magnitude.checked_mul(10).and_then(|m| m.checked_add(digit));
        let Some(next) = next else {
            return Err(ParseError::Overflow);
        };
        magnitude = next;
    }
    let signed = if negative { -magnitude } else { magnitude };
    let scaled = i64::try_from(signed).map_err(|_| ParseError::Overflow)?;
    Decimal::new(scaled, scale)
}

/// Validates a configuration key: 1 to [`MAX_KEY_LEN`] characters,
/// starting with a lowercase ASCII letter, then lowercase letters,
/// digits, `-`, or `_`.
pub fn validate_key(key: &str) -> Result<(), ParseError> {
    if key.is_empty() || key.len() > MAX_KEY_LEN {
        return Err(ParseError::InvalidKey);
    }
    let mut chars = key.chars();
    let first = chars.next().unwrap_or(' ');
    if !first.is_ascii_lowercase() {
        return Err(ParseError::InvalidKey);
    }
    for c in chars {
        if !c.is_ascii_lowercase() && !c.is_ascii_digit() && c != '-' && c != '_' {
            return Err(ParseError::InvalidKey);
        }
    }
    Ok(())
}

/// One `key=value` configuration line, stored trimmed.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct KeyValue {
    /// The configuration key, for example `mode`.
    pub key: String,
    /// The value, which may itself contain `=` and inner spaces.
    pub value: String,
}

impl KeyValue {
    /// Builds a key-value pair, trimming both sides and validating
    /// the key. The value must be non-empty and contain no control
    /// characters, so formatting it stays on one line.
    pub fn new(key: &str, value: &str) -> Result<Self, ParseError> {
        let key = key.trim();
        validate_key(key)?;
        let value = value.trim();
        if value.is_empty() {
            return Err(ParseError::EmptyValue);
        }
        for c in value.chars() {
            if c.is_control() {
                return Err(ParseError::InvalidCharacter(c));
            }
        }
        Ok(Self {
            key: key.to_owned(),
            value: value.to_owned(),
        })
    }
}

impl fmt::Display for KeyValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}={}", self.key, self.value)
    }
}

/// Parses a `key=value` line. Only the first `=` separates, spaces
/// around it are dropped, and ` mode = paper ` canonicalises to
/// `mode=paper`.
pub fn parse_key_value(input: &str) -> Result<KeyValue, ParseError> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err(ParseError::Empty);
    }
    let Some((key, value)) = trimmed.split_once('=') else {
        return Err(ParseError::MissingSeparator);
    };
    KeyValue::new(key, value)
}

/// Canonical text for a pair input: parse, then format.
pub fn canonical_pair(input: &str) -> Result<String, ParseError> {
    Ok(parse_pair(input)?.to_string())
}

/// Canonical text for a timeframe input: parse, then format.
pub fn canonical_timeframe(input: &str) -> Result<String, ParseError> {
    Ok(parse_timeframe(input)?.to_string())
}

/// Canonical text for a decimal input: parse, then format.
pub fn canonical_decimal(input: &str) -> Result<String, ParseError> {
    Ok(parse_decimal(input)?.to_string())
}

/// Canonical text for a key-value input: parse, then format.
pub fn canonical_key_value(input: &str) -> Result<String, ParseError> {
    Ok(parse_key_value(input)?.to_string())
}

/// Generates a random valid [`Pair`] with distinct base and quote.
pub fn gen_pair(rng: &mut Rng) -> Pair {
    let len = GENERATOR_ASSETS.len();
    let first = rng.pick_index(len);
    let bound = u64::try_from(len.saturating_sub(1)).unwrap_or(1);
    let offset = usize::try_from(rng.next_below(bound))
        .unwrap_or(0)
        .saturating_add(1);
    let second = first.saturating_add(offset) % len;
    let base = GENERATOR_ASSETS.get(first).copied().unwrap_or("BTC");
    let quote = GENERATOR_ASSETS.get(second).copied().unwrap_or("USDT");
    let fallback = Pair {
        base: "BTC".to_owned(),
        quote: "USDT".to_owned(),
    };
    Pair::new(base, quote).unwrap_or(fallback)
}

/// Generates a random valid [`Timeframe`].
pub fn gen_timeframe(rng: &mut Rng) -> Timeframe {
    let units = [
        TimeUnit::Minute,
        TimeUnit::Hour,
        TimeUnit::Day,
        TimeUnit::Week,
    ];
    let amount = GENERATOR_AMOUNTS
        .get(rng.pick_index(GENERATOR_AMOUNTS.len()))
        .copied()
        .unwrap_or(15);
    let unit = units
        .get(rng.pick_index(units.len()))
        .copied()
        .unwrap_or(TimeUnit::Minute);
    let fallback = Timeframe {
        amount: 15,
        unit: TimeUnit::Minute,
    };
    Timeframe::new(amount, unit).unwrap_or(fallback)
}

/// Generates a random valid [`Decimal`], including negative and zero
/// values and every scale from 0 to [`MAX_DECIMAL_SCALE`].
pub fn gen_decimal(rng: &mut Rng) -> Decimal {
    let magnitude = i64::try_from(rng.next_below(1_000_000)).unwrap_or(0);
    let scaled = if rng.next_bool() {
        magnitude.checked_neg().unwrap_or(magnitude)
    } else {
        magnitude
    };
    let scale = u32::try_from(rng.next_below(9)).unwrap_or(0);
    Decimal::new(scaled, scale).unwrap_or(Decimal {
        scaled: 0,
        scale: 0,
    })
}

/// Generates a random valid [`KeyValue`].
pub fn gen_key_value(rng: &mut Rng) -> KeyValue {
    let key = GENERATOR_KEYS
        .get(rng.pick_index(GENERATOR_KEYS.len()))
        .copied()
        .unwrap_or("mode");
    let value = GENERATOR_VALUES
        .get(rng.pick_index(GENERATOR_VALUES.len()))
        .copied()
        .unwrap_or("paper");
    let fallback = KeyValue {
        key: "mode".to_owned(),
        value: "paper".to_owned(),
    };
    KeyValue::new(key, value).unwrap_or(fallback)
}

/// Outcome of running a batch of invariant checks.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RoundTripReport {
    /// How many cases were checked.
    pub checked: usize,
    /// How many cases satisfied the invariant.
    pub passed: usize,
    /// One human-readable message per failing case.
    pub failures: Vec<String>,
}

impl RoundTripReport {
    /// Whether every checked case passed.
    pub fn is_ok(&self) -> bool {
        self.failures.is_empty() && self.checked == self.passed
    }

    /// How many cases failed.
    pub fn failed(&self) -> usize {
        self.checked.saturating_sub(self.passed)
    }

    /// Pass rate in basis points (10_000 is 100%), computed with
    /// checked-width integer arithmetic. An empty report is 10_000.
    pub fn pass_basis_points(&self) -> u32 {
        if self.checked == 0 {
            return 10_000;
        }
        let passed = u128::try_from(self.passed).unwrap_or(0);
        let checked = u128::try_from(self.checked).unwrap_or(1);
        let points = passed.saturating_mul(10_000) / checked;
        u32::try_from(points).unwrap_or(10_000)
    }

    /// Records one case outcome: `Ok` passes, `Err` fails with the
    /// given message.
    pub fn record(&mut self, outcome: Result<(), String>) {
        self.checked = self.checked.saturating_add(1);
        match outcome {
            Ok(()) => self.passed = self.passed.saturating_add(1),
            Err(message) => self.failures.push(message),
        }
    }

    /// Folds another report into this one.
    pub fn merge(&mut self, other: RoundTripReport) {
        self.checked = self.checked.saturating_add(other.checked);
        self.passed = self.passed.saturating_add(other.passed);
        self.failures.extend(other.failures);
    }
}

/// Checks the round-trip invariant for generated values: formatting a
/// generated value and parsing the text must give the same value and
/// the same text. `cases` may be zero, which checks nothing.
pub fn check_generated<T, F, G>(
    seed: u64,
    cases: usize,
    mut generate: F,
    parse: G,
) -> RoundTripReport
where
    T: PartialEq + fmt::Debug + fmt::Display,
    F: FnMut(&mut Rng) -> T,
    G: Fn(&str) -> Result<T, ParseError>,
{
    let mut rng = Rng::new(seed);
    let mut report = RoundTripReport::default();
    for _ in 0..cases {
        let value = generate(&mut rng);
        let text = value.to_string();
        let outcome = match parse(&text) {
            Ok(parsed) if parsed == value && parsed.to_string() == text => Ok(()),
            Ok(parsed) => Err(format!(
                "{text:?} round-tripped to {parsed:?}, not {value:?}"
            )),
            Err(error) => Err(format!("{text:?} failed to re-parse: {error}")),
        };
        report.record(outcome);
    }
    report
}

/// Checks that canonicalising each input twice gives the same text as
/// canonicalising it once. Inputs are expected to be accepted; a
/// rejected input counts as a failure here.
pub fn check_text_idempotent<F>(inputs: &[&str], canonicalize: F) -> RoundTripReport
where
    F: Fn(&str) -> Result<String, ParseError>,
{
    let mut report = RoundTripReport::default();
    for input in inputs {
        let outcome = match canonicalize(input) {
            Ok(once) => match canonicalize(&once) {
                Ok(twice) if twice == once => Ok(()),
                Ok(twice) => Err(format!(
                    "{input:?} canonicalised to {once:?} then {twice:?}"
                )),
                Err(error) => Err(format!("{once:?} failed to re-parse: {error}")),
            },
            Err(error) => Err(format!("{input:?} was rejected: {error}")),
        };
        report.record(outcome);
    }
    report
}

/// Checks that every input is rejected by `parse`. An input that
/// parses successfully counts as a failure.
pub fn check_rejected<T, F>(inputs: &[&str], parse: F) -> RoundTripReport
where
    T: fmt::Debug,
    F: Fn(&str) -> Result<T, ParseError>,
{
    let mut report = RoundTripReport::default();
    for input in inputs {
        let outcome = match parse(input) {
            Ok(value) => Err(format!("{input:?} unexpectedly parsed as {value:?}")),
            Err(_) => Ok(()),
        };
        report.record(outcome);
    }
    report
}

/// Round-trip checks for generated pairs.
pub fn check_generated_pairs(seed: u64, cases: usize) -> RoundTripReport {
    check_generated(seed, cases, gen_pair, parse_pair)
}

/// Round-trip checks for generated timeframes.
pub fn check_generated_timeframes(seed: u64, cases: usize) -> RoundTripReport {
    check_generated(seed, cases, gen_timeframe, parse_timeframe)
}

/// Round-trip checks for generated decimals.
pub fn check_generated_decimals(seed: u64, cases: usize) -> RoundTripReport {
    check_generated(seed, cases, gen_decimal, parse_decimal)
}

/// Round-trip checks for generated key-value lines.
pub fn check_generated_key_values(seed: u64, cases: usize) -> RoundTripReport {
    check_generated(seed, cases, gen_key_value, parse_key_value)
}

/// Runs every invariant in this module: generated round trips for all
/// four parsers (`cases_per_kind` each, derived seeds per kind) plus
/// rejection of every malformed-input table.
pub fn check_all_invariants(seed: u64, cases_per_kind: usize) -> RoundTripReport {
    let mut report = check_generated_pairs(seed, cases_per_kind);
    report.merge(check_generated_timeframes(
        seed.wrapping_add(1),
        cases_per_kind,
    ));
    report.merge(check_generated_decimals(
        seed.wrapping_add(2),
        cases_per_kind,
    ));
    report.merge(check_generated_key_values(
        seed.wrapping_add(3),
        cases_per_kind,
    ));
    report.merge(check_rejected(MALFORMED_PAIRS, parse_pair));
    report.merge(check_rejected(MALFORMED_TIMEFRAMES, parse_timeframe));
    report.merge(check_rejected(MALFORMED_DECIMALS, parse_decimal));
    report.merge(check_rejected(MALFORMED_KEY_VALUES, parse_key_value));
    report
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generated_values_round_trip_for_every_parser() {
        let pairs = check_generated_pairs(42, 200);
        assert!(pairs.is_ok(), "pair failures: {:?}", pairs.failures);
        assert_eq!(pairs.checked, 200);
        assert_eq!(pairs.passed, 200);

        let timeframes = check_generated_timeframes(7, 200);
        assert!(
            timeframes.is_ok(),
            "timeframe failures: {:?}",
            timeframes.failures
        );

        let decimals = check_generated_decimals(99, 500);
        assert!(
            decimals.is_ok(),
            "decimal failures: {:?}",
            decimals.failures
        );

        let key_values = check_generated_key_values(1234, 200);
        assert!(
            key_values.is_ok(),
            "key-value failures: {:?}",
            key_values.failures
        );
    }

    #[test]
    fn canonicalisation_is_idempotent() {
        let pairs = [" btc/usdt ", "ETH/BTC", "sol/usdc"];
        let report = check_text_idempotent(&pairs, canonical_pair);
        assert!(report.is_ok(), "failures: {:?}", report.failures);
        assert_eq!(canonical_pair(" btc/usdt ").expect("pair"), "BTC/USDT");

        let timeframes = ["015m", "4h", " 1d ", "2w"];
        let report = check_text_idempotent(&timeframes, canonical_timeframe);
        assert!(report.is_ok(), "failures: {:?}", report.failures);
        assert_eq!(canonical_timeframe("015m").expect("timeframe"), "15m");

        let decimals = ["0012.3400", "-0.00", ".5", "5.", "+3.140"];
        let report = check_text_idempotent(&decimals, canonical_decimal);
        assert!(report.is_ok(), "failures: {:?}", report.failures);
        assert_eq!(canonical_decimal("0012.3400").expect("decimal"), "12.34");
        assert_eq!(canonical_decimal("-0.00").expect("decimal"), "0");
        assert_eq!(canonical_decimal(".5").expect("decimal"), "0.5");
        assert_eq!(canonical_decimal("5.").expect("decimal"), "5");

        let lines = [" mode = paper ", "note=a=b", "risk_pct=1"];
        let report = check_text_idempotent(&lines, canonical_key_value);
        assert!(report.is_ok(), "failures: {:?}", report.failures);
        assert_eq!(
            canonical_key_value(" mode = paper ").expect("line"),
            "mode=paper"
        );
        assert_eq!(canonical_key_value("note=a=b").expect("line"), "note=a=b");
    }

    #[test]
    fn malformed_inputs_are_rejected_without_panicking() {
        assert!(check_rejected(MALFORMED_PAIRS, parse_pair).is_ok());
        assert!(check_rejected(MALFORMED_TIMEFRAMES, parse_timeframe).is_ok());
        assert!(check_rejected(MALFORMED_DECIMALS, parse_decimal).is_ok());
        assert!(check_rejected(MALFORMED_KEY_VALUES, parse_key_value).is_ok());

        for short in ["", " ", "x", "/", "=", ".", "-", "1"] {
            assert!(parse_pair(short).is_err(), "pair accepted {short:?}");
            assert!(parse_key_value(short).is_err(), "line accepted {short:?}");
        }
        assert_eq!(parse_pair(""), Err(ParseError::Empty));
        assert_eq!(parse_pair("BTC/BTC"), Err(ParseError::SameAsset));
        assert_eq!(parse_timeframe("0m"), Err(ParseError::ZeroAmount));
        assert_eq!(parse_timeframe("15x"), Err(ParseError::InvalidUnit('x')));
        assert_eq!(parse_decimal("."), Err(ParseError::MissingDigits));
        assert_eq!(parse_decimal("0.000000001"), Err(ParseError::ScaleTooLarge));
        assert_eq!(parse_key_value("Mode=paper"), Err(ParseError::InvalidKey));
        assert_eq!(parse_key_value("mode="), Err(ParseError::EmptyValue));
    }

    #[test]
    fn rng_is_deterministic_and_bounded() {
        let mut first = Rng::new(7);
        let mut second = Rng::new(7);
        for _ in 0..64 {
            assert_eq!(first.next_u64(), second.next_u64());
        }
        assert_ne!(Rng::new(1).next_u64(), Rng::new(2).next_u64());
        assert_ne!(Rng::new(0).next_u64(), 0);

        let mut rng = Rng::new(2024);
        assert_eq!(rng.next_below(0), 0);
        assert_eq!(rng.pick_index(0), 0);
        for _ in 0..200 {
            assert!(rng.next_below(10) < 10);
            assert!(rng.pick_index(5) < 5);
        }
    }

    #[test]
    fn decimal_values_are_exact_and_normalised() {
        let value = parse_decimal("12.34").expect("decimal");
        assert_eq!(value.scaled, 1234);
        assert_eq!(value.scale, 2);
        assert!(!value.is_zero());
        assert!(!value.is_negative());

        let small = parse_decimal("-0.001").expect("decimal");
        assert_eq!(small.scaled, -1);
        assert_eq!(small.scale, 3);
        assert!(small.is_negative());
        assert_eq!(small.to_string(), "-0.001");

        assert_eq!(
            Decimal::new(120, 2).expect("decimal"),
            parse_decimal("1.2").expect("decimal")
        );
        assert!(parse_decimal("0.000").expect("decimal").is_zero());
        assert_eq!(
            parse_decimal("9999999999999999999999"),
            Err(ParseError::Overflow)
        );
        assert_eq!(Decimal::new(1, 9), Err(ParseError::ScaleTooLarge));
    }

    #[test]
    fn timeframe_totals_and_pair_validation() {
        let frame = parse_timeframe("4h").expect("timeframe");
        assert_eq!(frame.amount, 4);
        assert_eq!(frame.unit, TimeUnit::Hour);
        assert_eq!(frame.total_minutes(), Some(240));
        assert_eq!(
            parse_timeframe("1w").expect("timeframe").total_minutes(),
            Some(10_080)
        );
        assert_eq!(
            Timeframe::new(0, TimeUnit::Minute),
            Err(ParseError::ZeroAmount)
        );

        let pair = parse_pair("eth/usdt").expect("pair");
        assert_eq!(pair.base, "ETH");
        assert_eq!(pair.quote, "USDT");
        assert_eq!(pair.to_string(), "ETH/USDT");
        assert!(Pair::new("BTC", "btc").is_err());
        assert!(Pair::new("B", "USDT").is_err());
        assert!(validate_key("risk_pct").is_ok());
        assert!(validate_key("Risk").is_err());
    }

    #[test]
    fn report_counts_and_all_invariants() {
        let mut report = RoundTripReport::default();
        assert!(report.is_ok());
        assert_eq!(report.pass_basis_points(), 10_000);
        report.record(Ok(()));
        report.record(Ok(()));
        report.record(Err("boom".to_owned()));
        assert!(!report.is_ok());
        assert_eq!(report.checked, 3);
        assert_eq!(report.passed, 2);
        assert_eq!(report.failed(), 1);
        assert_eq!(report.pass_basis_points(), 6_666);

        let all = check_all_invariants(42, 50);
        assert!(all.is_ok(), "failures: {:?}", all.failures);
        let malformed = MALFORMED_PAIRS.len() + MALFORMED_TIMEFRAMES.len();
        let malformed = malformed + MALFORMED_DECIMALS.len() + MALFORMED_KEY_VALUES.len();
        assert_eq!(all.checked, 200 + malformed);
        assert_eq!(all.passed, all.checked);
        assert_eq!(all.pass_basis_points(), 10_000);

        let empty = check_all_invariants(0, 0);
        assert!(empty.is_ok(), "failures: {:?}", empty.failures);
        assert_eq!(empty.checked, malformed);
    }
}
