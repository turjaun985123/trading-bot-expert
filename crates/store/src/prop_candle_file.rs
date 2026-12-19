//! Property-style round-trip invariants for candle line encoding.
//!
//! A stored candle is one comma-separated line:
//!
//! ```text
//! open_time_ms,open,high,low,close,volume
//! ```
//!
//! Prices and volume are unsigned integers scaled by [`SCALE`] (eight
//! decimal places), never binary floating point, so encoding and then
//! decoding must reproduce a candle *exactly*. This module states that
//! expectation as executable invariants and provides a deterministic
//! generator so tests can exercise thousands of synthetic candles without
//! any external property-testing crate, randomness source, network, or
//! file I/O. The generated candles are synthetic test data shaped like
//! 15-minute BTCUSDT candles; they are not market data and imply nothing
//! about prices or strategy performance.
//!
//! The invariants checked here are:
//!
//! * `decode(encode(candle)) == candle` for every well-formed candle.
//! * Encoding is canonical: `encode(decode(line))` is a fixed point, so
//!   re-encoding a canonical line returns the identical string.
//! * Every encoded line has exactly [`FIELD_COUNT`] fields.
//! * OHLC ordering (`low <= open, close <= high`) survives a round trip,
//!   and lines violating it are rejected rather than stored.
//! * In a series, open times strictly increase in 15-minute steps.
//! * Malformed, truncated, or overflowing input is rejected with an
//!   error, never a panic.
//!
//! The module is fully self-contained (std only) and defines its own
//! small types so it can be reused by any store backend.

use std::fmt;

/// Number of scaled units in one whole price or volume unit.
pub const SCALE: u64 = 100_000_000;

/// Number of fractional decimal digits written by the encoder.
pub const FRACTION_DIGITS: usize = 8;

/// Number of comma-separated fields in one candle line.
pub const FIELD_COUNT: usize = 6;

/// Duration of one 15-minute candle interval, in milliseconds.
pub const INTERVAL_15M_MS: u64 = 900_000;

/// Maximum accepted length, in bytes, of one candle line.
pub const MAX_LINE_BYTES: usize = 512;

/// Maximum number of candles [`generate_series`] will produce at once.
pub const MAX_GENERATED_SERIES: usize = 100_000;

/// Seed used when a caller passes zero, which would freeze xorshift.
pub const DEFAULT_SEED: u64 = 0x9e37_79b9_7f4a_7c15;

/// Starting price for generated series, scaled: 67,000 whole units.
pub const DEFAULT_BASE_PRICE_SCALED: u64 = 67_000 * SCALE;

/// Lowest price the generator's random walk is clamped to, scaled.
pub const MIN_GENERATED_PRICE_SCALED: u64 = 1_000 * SCALE;

/// Highest price the generator's random walk is clamped to, scaled.
pub const MAX_GENERATED_PRICE_SCALED: u64 = 1_000_000 * SCALE;

/// Powers of ten up to `10^8`, indexed by exponent.
pub const POW10: [u64; 9] = [
    1,
    10,
    100,
    1_000,
    10_000,
    100_000,
    1_000_000,
    10_000_000,
    100_000_000,
];

/// One OHLCV candle with scaled-integer prices and volume.
///
/// All price and volume fields are scaled by [`SCALE`]; for example a
/// close of `67_000 * SCALE` means 67000.00000000. A candle is
/// well-formed when `low <= open <= high` and `low <= close <= high`;
/// volume may be zero.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Candle {
    /// Candle open time, milliseconds since the Unix epoch.
    pub open_time_ms: u64,
    /// Open price, scaled by [`SCALE`].
    pub open: u64,
    /// Highest price, scaled by [`SCALE`].
    pub high: u64,
    /// Lowest price, scaled by [`SCALE`].
    pub low: u64,
    /// Close price, scaled by [`SCALE`].
    pub close: u64,
    /// Traded volume, scaled by [`SCALE`]; zero is allowed.
    pub volume: u64,
}

impl Candle {
    /// Creates a candle from already-scaled fields.
    pub const fn new(
        open_time_ms: u64,
        open: u64,
        high: u64,
        low: u64,
        close: u64,
        volume: u64,
    ) -> Self {
        Self {
            open_time_ms,
            open,
            high,
            low,
            close,
            volume,
        }
    }

    /// Returns true when OHLC ordering holds: the low is no greater
    /// than open and close, and the high is no smaller than either.
    pub const fn is_well_formed(&self) -> bool {
        self.low <= self.open
            && self.low <= self.close
            && self.open <= self.high
            && self.close <= self.high
    }

    /// Returns the larger of open and close, scaled.
    pub const fn body_high(&self) -> u64 {
        if self.open >= self.close {
            self.open
        } else {
            self.close
        }
    }

    /// Returns the smaller of open and close, scaled.
    pub const fn body_low(&self) -> u64 {
        if self.open <= self.close {
            self.open
        } else {
            self.close
        }
    }

    /// Returns `high - low`, scaled, saturating at zero for malformed
    /// candles instead of underflowing.
    pub const fn range(&self) -> u64 {
        self.high.saturating_sub(self.low)
    }

    /// Returns true when the open time falls on a 15-minute boundary.
    pub const fn is_aligned_15m(&self) -> bool {
        is_aligned_15m(self.open_time_ms)
    }
}

/// Why a candle line could not be decoded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CandleLineError {
    /// The line was empty or only whitespace.
    EmptyLine,
    /// The line exceeded [`MAX_LINE_BYTES`].
    LineTooLong {
        /// Maximum accepted length in bytes.
        max_bytes: usize,
        /// Length of the rejected line in bytes.
        found_bytes: usize,
    },
    /// The line did not contain exactly [`FIELD_COUNT`] fields.
    WrongFieldCount {
        /// Number of fields a candle line must have.
        expected: usize,
        /// Number of fields the line actually had.
        found: usize,
    },
    /// A field was not a valid unsigned integer or decimal string.
    InvalidField {
        /// Zero-based index of the offending field.
        index: usize,
        /// The rejected field text.
        value: String,
    },
    /// A field was numeric but too large to represent exactly.
    Overflow {
        /// Zero-based index of the offending field.
        index: usize,
        /// The rejected field text.
        value: String,
    },
    /// OHLC ordering was violated, e.g. `high < close` or `low > open`.
    InvalidOhlc,
}

impl fmt::Display for CandleLineError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyLine => write!(f, "empty candle line"),
            Self::LineTooLong {
                max_bytes,
                found_bytes,
            } => write!(f, "candle line is {found_bytes} bytes, max {max_bytes}"),
            Self::WrongFieldCount { expected, found } => {
                write!(f, "expected {expected} fields, found {found}")
            }
            Self::InvalidField { index, value } => {
                write!(f, "invalid candle field {index}: {value:?}")
            }
            Self::Overflow { index, value } => {
                write!(f, "candle field {index} overflows: {value:?}")
            }
            Self::InvalidOhlc => write!(f, "candle OHLC ordering is invalid"),
        }
    }
}

impl std::error::Error for CandleLineError {}

/// A decode failure tied to one line of a multi-line text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LineDecodeError {
    /// Zero-based index of the offending line within the text.
    pub line_index: usize,
    /// Why that line failed to decode.
    pub kind: CandleLineError,
}

impl fmt::Display for LineDecodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "line {}: {}", self.line_index, self.kind)
    }
}

impl std::error::Error for LineDecodeError {}

/// Formats a scaled value with exactly [`FRACTION_DIGITS`] decimals.
///
/// This is the canonical textual form: `format_scaled(150_000_000)` is
/// `"1.50000000"`. Fixed width makes canonical lines unique, which is
/// what lets the round-trip invariant compare strings exactly.
pub fn format_scaled(value: u64) -> String {
    format!("{}.{:08}", value / SCALE, value % SCALE)
}

/// Parses a non-negative decimal string into a scaled value.
///
/// Accepts ASCII digits with an optional fractional part of one to
/// [`FRACTION_DIGITS`] digits, such as `"67000"`, `"67000.5"`, or
/// `"67000.50000000"`. Signs, exponents, spaces, empty integer or
/// fractional parts, excess precision, and values that would overflow
/// `u64` when scaled all return `None`; this never panics.
pub fn parse_scaled(text: &str) -> Option<u64> {
    if text.is_empty() || text.len() > MAX_LINE_BYTES {
        return None;
    }
    let (whole_text, fraction_text) = match text.split_once('.') {
        Some((whole, fraction)) => (whole, Some(fraction)),
        None => (text, None),
    };
    if whole_text.is_empty() || !whole_text.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let whole: u64 = whole_text.parse().ok()?;
    let scaled_whole = whole.checked_mul(SCALE)?;
    let fraction_scaled = match fraction_text {
        None => 0,
        Some(fraction) => {
            if fraction.is_empty()
                || fraction.len() > FRACTION_DIGITS
                || !fraction.bytes().all(|byte| byte.is_ascii_digit())
            {
                return None;
            }
            let fraction_value: u64 = fraction.parse().ok()?;
            let padding = POW10.get(FRACTION_DIGITS - fraction.len())?;
            fraction_value.checked_mul(*padding)?
        }
    };
    scaled_whole.checked_add(fraction_scaled)
}

/// Returns true when two scaled values differ by at most `tolerance`.
///
/// Exact equality is the norm for this module; this helper exists for
/// callers comparing against externally rounded values without ever
/// resorting to floating point.
pub const fn approx_eq_scaled(left: u64, right: u64, tolerance: u64) -> bool {
    left.abs_diff(right) <= tolerance
}

/// Returns true when `open_time_ms` falls on a 15-minute boundary.
pub const fn is_aligned_15m(open_time_ms: u64) -> bool {
    open_time_ms.is_multiple_of(INTERVAL_15M_MS)
}

/// Returns the greatest 15-minute boundary at or before `open_time_ms`.
pub const fn align_down_15m(open_time_ms: u64) -> u64 {
    open_time_ms - open_time_ms % INTERVAL_15M_MS
}

/// Counts comma-separated fields in a line; an empty line has none.
pub fn count_fields(line: &str) -> usize {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        0
    } else {
        trimmed.split(',').count()
    }
}

/// Encodes one candle as its canonical line, without a trailing newline.
///
/// Encoding is total: even a malformed candle encodes to a line, and
/// decoding that line then reports the OHLC violation. Callers that
/// want only storable candles should check [`Candle::is_well_formed`]
/// or run [`check_round_trip`] first.
pub fn encode_candle(candle: &Candle) -> String {
    format!(
        "{},{},{},{},{},{}",
        candle.open_time_ms,
        format_scaled(candle.open),
        format_scaled(candle.high),
        format_scaled(candle.low),
        format_scaled(candle.close),
        format_scaled(candle.volume)
    )
}

/// Decodes one candle line.
///
/// Surrounding whitespace (including a trailing `\r` or `\n`) is
/// ignored, and non-canonical but unambiguous decimals such as
/// `"67000.5"` are accepted; re-encoding yields the canonical form.
/// Anything else malformed returns an error instead of panicking.
pub fn decode_candle(line: &str) -> Result<Candle, CandleLineError> {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return Err(CandleLineError::EmptyLine);
    }
    if trimmed.len() > MAX_LINE_BYTES {
        return Err(CandleLineError::LineTooLong {
            max_bytes: MAX_LINE_BYTES,
            found_bytes: trimmed.len(),
        });
    }
    let fields: Vec<&str> = trimmed.split(',').collect();
    if fields.len() != FIELD_COUNT {
        return Err(CandleLineError::WrongFieldCount {
            expected: FIELD_COUNT,
            found: fields.len(),
        });
    }
    let open_time_ms = parse_open_time(fields[0])?;
    let open = parse_price_field(fields[1], 1)?;
    let high = parse_price_field(fields[2], 2)?;
    let low = parse_price_field(fields[3], 3)?;
    let close = parse_price_field(fields[4], 4)?;
    let volume = parse_price_field(fields[5], 5)?;
    let candle = Candle::new(open_time_ms, open, high, low, close, volume);
    if candle.is_well_formed() {
        Ok(candle)
    } else {
        Err(CandleLineError::InvalidOhlc)
    }
}

/// Parses the open-time field as unsigned decimal milliseconds.
pub fn parse_open_time(text: &str) -> Result<u64, CandleLineError> {
    if text.is_empty() || !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(CandleLineError::InvalidField {
            index: 0,
            value: text.to_string(),
        });
    }
    text.parse::<u64>().map_err(|_| CandleLineError::Overflow {
        index: 0,
        value: text.to_string(),
    })
}

/// Parses one scaled price or volume field, tagging errors with `index`.
pub fn parse_price_field(text: &str, index: usize) -> Result<u64, CandleLineError> {
    match parse_scaled(text) {
        Some(value) => Ok(value),
        None => {
            if looks_like_overflow(text) {
                Err(CandleLineError::Overflow {
                    index,
                    value: text.to_string(),
                })
            } else {
                Err(CandleLineError::InvalidField {
                    index,
                    value: text.to_string(),
                })
            }
        }
    }
}

/// Returns true when `text` is a well-shaped decimal that is simply
/// too large, as opposed to malformed. Used only to label errors.
pub fn looks_like_overflow(text: &str) -> bool {
    let (whole, fraction_ok) = match text.split_once('.') {
        Some((whole, fraction)) => (
            whole,
            !fraction.is_empty()
                && fraction.len() <= FRACTION_DIGITS
                && fraction.bytes().all(|byte| byte.is_ascii_digit()),
        ),
        None => (text, true),
    };
    fraction_ok
        && !whole.is_empty()
        && whole.bytes().all(|byte| byte.is_ascii_digit())
        && parse_scaled(text).is_none()
}

/// Returns the canonical form of a decodable line.
///
/// Canonicalizing is idempotent: applying it to its own output returns
/// the identical string. That fixed-point property is one of the
/// invariants the tests exercise over generated and hand-written lines.
pub fn canonicalize_line(line: &str) -> Result<String, CandleLineError> {
    let candle = decode_candle(line)?;
    Ok(encode_candle(&candle))
}

/// Returns true when `line` is already in canonical encoded form.
pub fn is_canonical_line(line: &str) -> bool {
    match canonicalize_line(line) {
        Ok(canonical) => canonical == line.trim(),
        Err(_) => false,
    }
}

/// Encodes a series as newline-terminated lines, one candle per line.
///
/// An empty series encodes to an empty string.
pub fn encode_series(candles: &[Candle]) -> String {
    let mut text = String::new();
    for candle in candles {
        text.push_str(&encode_candle(candle));
        text.push('\n');
    }
    text
}

/// Decodes newline-separated candle lines.
///
/// Blank lines are skipped, so a trailing newline is harmless. The
/// first malformed line aborts decoding with its zero-based line index;
/// no partial series is returned.
pub fn decode_series(text: &str) -> Result<Vec<Candle>, LineDecodeError> {
    let mut candles = Vec::new();
    for (line_index, line) in text.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        match decode_candle(line) {
            Ok(candle) => candles.push(candle),
            Err(kind) => return Err(LineDecodeError { line_index, kind }),
        }
    }
    Ok(candles)
}

/// A deterministic xorshift64* generator for property-style tests.
///
/// The same seed always yields the same sequence on every platform,
/// which keeps failures reproducible in CI. It is a test-data
/// generator only: not cryptographic, not a market simulator.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeterministicRng {
    /// Current xorshift state; never zero after construction.
    pub state: u64,
}

impl DeterministicRng {
    /// Creates a generator from `seed`; zero maps to [`DEFAULT_SEED`]
    /// because xorshift is stuck at zero forever.
    pub const fn new(seed: u64) -> Self {
        let state = if seed == 0 { DEFAULT_SEED } else { seed };
        Self { state }
    }

    /// Returns the current state, e.g. to log a failing sequence.
    pub const fn state(&self) -> u64 {
        self.state
    }

    /// Returns the next pseudo-random `u64`.
    pub fn next_u64(&mut self) -> u64 {
        let mut value = self.state;
        value ^= value >> 12;
        value ^= value << 25;
        value ^= value >> 27;
        self.state = value;
        value.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }

    /// Returns a value in `0..bound`, or zero when `bound` is zero.
    ///
    /// Modulo reduction is slightly biased, which is acceptable for
    /// generating test candles and keeps the mapping obvious.
    pub fn next_below(&mut self, bound: u64) -> u64 {
        if bound == 0 {
            0
        } else {
            self.next_u64() % bound
        }
    }

    /// Returns a value in `low..=high`, or `low` when `low >= high`.
    pub fn next_inclusive(&mut self, low: u64, high: u64) -> u64 {
        if low >= high {
            low
        } else if high - low == u64::MAX {
            self.next_u64()
        } else {
            low + self.next_below(high - low + 1)
        }
    }

    /// Returns a pseudo-random boolean.
    pub fn next_bool(&mut self) -> bool {
        self.next_u64() & 1 == 1
    }
}

impl Default for DeterministicRng {
    fn default() -> Self {
        Self::new(DEFAULT_SEED)
    }
}

/// Generates one well-formed synthetic candle near `base_price`.
///
/// Open and close wander within a few hundred whole units of the base,
/// the high is at or above both, the low at or below both, and volume
/// ranges from zero upward. Saturating arithmetic keeps even extreme
/// base prices panic-free and well-formed.
pub fn generate_candle(rng: &mut DeterministicRng, open_time_ms: u64, base_price: u64) -> Candle {
    let wander = 250 * SCALE;
    let open = shift_price(base_price, rng.next_below(wander * 2), wander);
    let close = shift_price(open, rng.next_below(wander * 2), wander);
    let high = open.max(close).saturating_add(rng.next_below(50 * SCALE));
    let low = open.min(close).saturating_sub(rng.next_below(50 * SCALE));
    let volume = rng.next_below(1_000 * SCALE);
    Candle::new(open_time_ms, open, high, low, close, volume)
}

/// Moves `price` by `offset - center`, saturating at the `u64` edges.
pub const fn shift_price(price: u64, offset: u64, center: u64) -> u64 {
    if offset >= center {
        price.saturating_add(offset - center)
    } else {
        price.saturating_sub(center - offset)
    }
}

/// Generates a synthetic 15-minute series from `seed`.
///
/// Open times start at `start_ms` and advance by [`INTERVAL_15M_MS`]
/// (saturating at `u64::MAX`), so an aligned start yields an aligned
/// series. Prices follow a clamped random walk beginning at
/// [`DEFAULT_BASE_PRICE_SCALED`]. `count` is capped at
/// [`MAX_GENERATED_SERIES`] so a stray huge argument cannot allocate
/// unbounded memory in a test.
pub fn generate_series(seed: u64, count: usize, start_ms: u64) -> Vec<Candle> {
    let capped = count.min(MAX_GENERATED_SERIES);
    let mut rng = DeterministicRng::new(seed);
    let mut candles = Vec::with_capacity(capped);
    let mut base_price = DEFAULT_BASE_PRICE_SCALED;
    for index in 0..capped {
        let offset = (index as u64).saturating_mul(INTERVAL_15M_MS);
        let open_time_ms = start_ms.saturating_add(offset);
        let candle = generate_candle(&mut rng, open_time_ms, base_price);
        base_price = candle
            .close
            .clamp(MIN_GENERATED_PRICE_SCALED, MAX_GENERATED_PRICE_SCALED);
        candles.push(candle);
    }
    candles
}

/// One broken round-trip or series invariant.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InvariantViolation {
    /// The candle itself violates OHLC ordering.
    OhlcOrdering {
        /// Index of the offending candle.
        index: usize,
    },
    /// The encoded line did not decode at all.
    DecodeFailed {
        /// Index of the offending candle or line.
        index: usize,
    },
    /// Decoding the encoded line produced a different candle.
    RoundTripMismatch {
        /// Index of the offending candle.
        index: usize,
    },
    /// Re-encoding a decoded line changed the string.
    NonCanonicalEncoding {
        /// Index of the offending candle or line.
        index: usize,
    },
    /// The encoded line had the wrong number of fields.
    FieldCount {
        /// Index of the offending candle or line.
        index: usize,
        /// Number of fields actually found.
        found: usize,
    },
    /// An open time did not strictly increase over its predecessor.
    TimeNotIncreasing {
        /// Index of the offending candle.
        index: usize,
        /// Open time of the previous candle.
        previous_ms: u64,
        /// Open time of the offending candle.
        current_ms: u64,
    },
    /// An open time was not on a 15-minute boundary.
    TimeNotAligned15m {
        /// Index of the offending candle.
        index: usize,
        /// The unaligned open time.
        open_time_ms: u64,
    },
}

/// Outcome of an invariant check over a batch of candles or lines.
///
/// Every violation found is collected instead of stopping at the first,
/// so one test run shows the full extent of a regression.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct InvariantReport {
    /// Number of candles or lines examined.
    pub checked: usize,
    /// All violations found, in input order.
    pub violations: Vec<InvariantViolation>,
}

impl InvariantReport {
    /// Returns true when no invariant was violated.
    pub fn is_ok(&self) -> bool {
        self.violations.is_empty()
    }

    /// Returns how many violations were found.
    pub fn violation_count(&self) -> usize {
        self.violations.len()
    }
}

/// Checks the per-candle round-trip invariants over `candles`.
///
/// For each candle this verifies OHLC ordering, that the encoded line
/// has [`FIELD_COUNT`] fields, that decoding reproduces the candle
/// exactly, and that re-encoding is a fixed point.
pub fn check_round_trip(candles: &[Candle]) -> InvariantReport {
    let mut report = InvariantReport {
        checked: candles.len(),
        violations: Vec::new(),
    };
    for (index, candle) in candles.iter().enumerate() {
        if !candle.is_well_formed() {
            report
                .violations
                .push(InvariantViolation::OhlcOrdering { index });
        }
        let line = encode_candle(candle);
        let found = count_fields(&line);
        if found != FIELD_COUNT {
            report
                .violations
                .push(InvariantViolation::FieldCount { index, found });
        }
        match decode_candle(&line) {
            Ok(decoded) => {
                if decoded != *candle {
                    report
                        .violations
                        .push(InvariantViolation::RoundTripMismatch { index });
                }
                if encode_candle(&decoded) != line {
                    report
                        .violations
                        .push(InvariantViolation::NonCanonicalEncoding { index });
                }
            }
            Err(_) => {
                report
                    .violations
                    .push(InvariantViolation::DecodeFailed { index });
            }
        }
    }
    report
}

/// Checks round-trip invariants plus series-level time invariants.
///
/// On top of [`check_round_trip`], open times must strictly increase
/// and each must fall on a 15-minute boundary.
pub fn check_series_invariants(candles: &[Candle]) -> InvariantReport {
    let mut report = check_round_trip(candles);
    let mut previous_ms: Option<u64> = None;
    for (index, candle) in candles.iter().enumerate() {
        if !candle.is_aligned_15m() {
            let violation = InvariantViolation::TimeNotAligned15m {
                index,
                open_time_ms: candle.open_time_ms,
            };
            report.violations.push(violation);
        }
        if let Some(previous) = previous_ms {
            if candle.open_time_ms <= previous {
                let violation = InvariantViolation::TimeNotIncreasing {
                    index,
                    previous_ms: previous,
                    current_ms: candle.open_time_ms,
                };
                report.violations.push(violation);
            }
        }
        previous_ms = Some(candle.open_time_ms);
    }
    report
}

/// Checks that each line decodes and is already in canonical form.
///
/// This is the line-side counterpart of [`check_round_trip`]: feed it
/// lines read from storage and any non-canonical or undecodable line is
/// reported by index.
pub fn check_line_invariants(lines: &[&str]) -> InvariantReport {
    let mut report = InvariantReport {
        checked: lines.len(),
        violations: Vec::new(),
    };
    for (index, line) in lines.iter().enumerate() {
        let found = count_fields(line);
        if found != FIELD_COUNT {
            report
                .violations
                .push(InvariantViolation::FieldCount { index, found });
        }
        match decode_candle(line) {
            Ok(candle) => {
                if encode_candle(&candle) != line.trim() {
                    report
                        .violations
                        .push(InvariantViolation::NonCanonicalEncoding { index });
                }
            }
            Err(_) => {
                report
                    .violations
                    .push(InvariantViolation::DecodeFailed { index });
            }
        }
    }
    report
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An aligned 15-minute start time used across the tests.
    fn aligned_start() -> u64 {
        INTERVAL_15M_MS * 1_888_889
    }

    #[test]
    fn round_trip_holds_for_many_generated_series() {
        for seed in 0..200_u64 {
            let candles = generate_series(seed, 24, aligned_start());
            let report = check_series_invariants(&candles);
            assert!(report.is_ok(), "seed {seed}: {:?}", report.violations);
            assert_eq!(report.checked, 24);
            for candle in &candles {
                let line = encode_candle(candle);
                assert_eq!(decode_candle(&line), Ok(*candle), "seed {seed}");
                assert!(is_canonical_line(&line), "seed {seed}: {line}");
            }
        }
    }

    #[test]
    fn series_text_round_trip_is_exact() {
        for seed in [1_u64, 42, 9_999, u64::MAX] {
            let candles = generate_series(seed, 40, aligned_start());
            let text = encode_series(&candles);
            assert!(text.ends_with('\n'));
            assert_eq!(decode_series(&text), Ok(candles));
        }
        assert_eq!(encode_series(&[]), "");
        assert_eq!(decode_series(""), Ok(Vec::new()));
        assert_eq!(decode_series("\n\n"), Ok(Vec::new()));
    }

    #[test]
    fn canonicalization_is_idempotent() {
        let inputs = [
            "1700000100000,67000,67100.5,66900.25,67050,12.5",
            "000900000,0,0.00000001,0,0.00000001,0",
            " 900000,1.50000000,2,1,1.5,3 ",
        ];
        for input in inputs {
            let once = canonicalize_line(input).expect("input should decode");
            let twice = canonicalize_line(&once).expect("canonical should decode");
            assert_eq!(once, twice, "input {input:?}");
            assert!(is_canonical_line(&once));
            assert_eq!(decode_candle(input), decode_candle(&once));
        }
        assert!(!is_canonical_line(inputs[0]));
        assert!(!is_canonical_line("not a candle"));
    }

    #[test]
    fn encoded_lines_have_six_fields_and_fixed_decimals() {
        let candles = generate_series(7, 100, aligned_start());
        for candle in &candles {
            let line = encode_candle(candle);
            assert_eq!(count_fields(&line), FIELD_COUNT);
            assert!(!line.contains(' '), "{line}");
            let fields: Vec<&str> = line.split(',').collect();
            assert_eq!(fields[0].parse::<u64>(), Ok(candle.open_time_ms));
            for field in &fields[1..] {
                let (_, fraction) = field.split_once('.').expect("decimal point");
                assert_eq!(fraction.len(), FRACTION_DIGITS, "{line}");
            }
        }
        assert_eq!(count_fields(""), 0);
        assert_eq!(count_fields("1,2,3"), 3);
    }

    #[test]
    fn ohlc_ordering_survives_round_trip() {
        let candles = generate_series(123, 200, aligned_start());
        for candle in &candles {
            assert!(candle.is_well_formed());
            assert!(candle.low <= candle.body_low());
            assert!(candle.body_high() <= candle.high);
            let decoded = decode_candle(&encode_candle(candle)).expect("decode");
            assert!(decoded.is_well_formed());
            assert_eq!(decoded.range(), candle.range());
        }
        let flat = Candle::new(0, 5 * SCALE, 5 * SCALE, 5 * SCALE, 5 * SCALE, 0);
        assert_eq!(decode_candle(&encode_candle(&flat)), Ok(flat));
        assert_eq!(flat.range(), 0);
    }

    #[test]
    fn generated_times_strictly_increase_by_15_minutes() {
        let candles = generate_series(55, 96, aligned_start());
        assert_eq!(candles.len(), 96);
        for pair in candles.windows(2) {
            assert!(pair[0].is_aligned_15m());
            assert_eq!(pair[1].open_time_ms - pair[0].open_time_ms, INTERVAL_15M_MS);
        }
        assert_eq!(align_down_15m(aligned_start() + 123), aligned_start());
        assert!(is_aligned_15m(0));
        assert!(!is_aligned_15m(1));
    }

    #[test]
    fn malformed_lines_are_rejected_without_panicking() {
        let bad_lines = [
            "",
            "   ",
            "900000,1,2,1,1.5",
            "900000,1,2,1,1.5,3,4",
            "-900000,1,2,1,1.5,3",
            "+900000,1,2,1,1.5,3",
            "900000,-1,2,1,1.5,3",
            "900000,1e3,2,1,1.5,3",
            "900000,NaN,2,1,1.5,3",
            "900000,inf,2,1,1.5,3",
            "900000,.5,2,1,1.5,3",
            "900000,1.,2,1,1.5,3",
            "900000,1.000000001,2,1,1.5,3",
            "900000,,2,1,1.5,3",
            "900000, 1,2,1,1.5,3",
            "900000,1,0.5,1,1.5,3",
            "900000,1,2,1.6,1.5,3",
            "900000,99999999999999999999,2,1,1.5,3",
            "99999999999999999999,1,2,1,1.5,3",
            "open_time,open,high,low,close,volume",
        ];
        for line in bad_lines {
            assert!(decode_candle(line).is_err(), "should reject {line:?}");
            assert!(!is_canonical_line(line));
        }
        let long_line = "9".repeat(MAX_LINE_BYTES + 1);
        let long_result = decode_candle(&long_line);
        assert!(matches!(
            long_result,
            Err(CandleLineError::LineTooLong { .. })
        ));
        let short_result = decode_candle("1,2,3");
        let expected_short = CandleLineError::WrongFieldCount {
            expected: 6,
            found: 3,
        };
        assert_eq!(short_result, Err(expected_short));
        let ohlc_result = decode_candle("900000,1,0.5,1,1.5,3");
        assert_eq!(ohlc_result, Err(CandleLineError::InvalidOhlc));
    }

    #[test]
    fn truncated_and_garbage_lines_never_panic() {
        let candles = generate_series(9, 10, aligned_start());
        for candle in &candles {
            let line = encode_candle(candle);
            for end in 0..=line.len() {
                if let Ok(decoded) = decode_candle(&line[..end]) {
                    assert!(decoded.is_well_formed());
                    assert!(is_canonical_line(&encode_candle(&decoded)));
                }
            }
        }
        let mut rng = DeterministicRng::new(31);
        let alphabet = b"0123456789,.-+eE \tabcXYZ";
        for _ in 0..2_000 {
            let length = rng.next_below(80) as usize;
            let mut text = String::new();
            for _ in 0..length {
                let pick = rng.next_below(alphabet.len() as u64) as usize;
                text.push(char::from(alphabet[pick]));
            }
            if let Ok(decoded) = decode_candle(&text) {
                assert_eq!(decode_candle(&encode_candle(&decoded)), Ok(decoded));
            }
        }
    }

    #[test]
    fn boundary_values_round_trip_exactly() {
        let zero = Candle::default();
        assert_eq!(decode_candle(&encode_candle(&zero)), Ok(zero));
        let extremes = Candle::new(u64::MAX, 0, u64::MAX, 0, u64::MAX, u64::MAX);
        assert!(extremes.is_well_formed());
        assert_eq!(decode_candle(&encode_candle(&extremes)), Ok(extremes));
        assert_eq!(format_scaled(0), "0.00000000");
        assert_eq!(format_scaled(SCALE - 1), "0.99999999");
        assert_eq!(parse_scaled("0.00000001"), Some(1));
        assert_eq!(
            parse_scaled("67000.50000000"),
            Some(67_000 * SCALE + SCALE / 2)
        );
        assert_eq!(parse_scaled("184467440737.09551615"), Some(u64::MAX));
        assert_eq!(parse_scaled("184467440737.09551616"), None);
        assert_eq!(parse_scaled(""), None);
        assert!(approx_eq_scaled(100, 103, 3));
        assert!(!approx_eq_scaled(100, 104, 3));
    }

    #[test]
    fn generator_is_deterministic_per_seed() {
        let first = generate_series(42, 30, aligned_start());
        let second = generate_series(42, 30, aligned_start());
        let other = generate_series(43, 30, aligned_start());
        assert_eq!(first, second);
        assert_ne!(first, other);
        assert_eq!(
            generate_series(0, 5, 0),
            generate_series(DEFAULT_SEED, 5, 0)
        );
        assert!(generate_series(1, usize::MAX, 0).len() <= MAX_GENERATED_SERIES);
        let mut rng = DeterministicRng::default();
        assert_eq!(rng.next_below(0), 0);
        assert_eq!(rng.next_inclusive(5, 5), 5);
        assert_eq!(rng.next_inclusive(9, 3), 9);
        for _ in 0..1_000 {
            assert!(rng.next_below(10) < 10);
            let value = rng.next_inclusive(3, 7);
            assert!((3..=7).contains(&value));
        }
    }

    #[test]
    fn mutating_last_close_digit_changes_or_rejects() {
        let candles = generate_series(2024, 100, aligned_start());
        for candle in &candles {
            let line = encode_candle(candle);
            let fields: Vec<&str> = line.split(',').collect();
            let close = fields[4];
            let last = close.chars().last().expect("close field");
            let replacement = if last == '9' { '8' } else { '9' };
            let mut mutated_close = close[..close.len() - 1].to_string();
            mutated_close.push(replacement);
            let mut parts = fields;
            parts[4] = &mutated_close;
            let mutated = parts.join(",");
            if let Ok(decoded) = decode_candle(&mutated) {
                assert_ne!(decoded, *candle, "{line} vs {mutated}");
            }
        }
    }

    #[test]
    fn checkers_report_violations_by_index() {
        let good = generate_series(3, 4, aligned_start());
        assert!(check_round_trip(&good).is_ok());
        assert!(check_series_invariants(&good).is_ok());
        let lines: Vec<String> = good.iter().map(encode_candle).collect();
        let line_refs: Vec<&str> = lines.iter().map(String::as_str).collect();
        assert!(check_line_invariants(&line_refs).is_ok());

        let mut bad = good.clone();
        bad[1].open_time_ms = bad[0].open_time_ms;
        bad[2].open_time_ms += 1;
        bad[3].high = bad[3].close - 1;
        let report = check_series_invariants(&bad);
        assert!(!report.is_ok());
        assert!(report.violation_count() >= 3, "{:?}", report.violations);
        let has_time = report.violations.iter().any(|violation| {
            matches!(
                violation,
                InvariantViolation::TimeNotIncreasing { index: 1, .. }
            )
        });
        assert!(has_time);
        let has_alignment = report.violations.iter().any(|violation| {
            matches!(
                violation,
                InvariantViolation::TimeNotAligned15m { index: 2, .. }
            )
        });
        assert!(has_alignment);
        let has_ohlc = report
            .violations
            .iter()
            .any(|violation| matches!(violation, InvariantViolation::OhlcOrdering { index: 3 }));
        assert!(has_ohlc);

        let mixed = [
            "900000,1,2,1,1.5,3",
            "900000,1.00000000,2.00000000,1.00000000,1.50000000,3.00000000",
        ];
        let line_report = check_line_invariants(&mixed);
        assert_eq!(line_report.checked, 2);
        let has_non_canonical = line_report.violations.iter().any(|violation| {
            matches!(
                violation,
                InvariantViolation::NonCanonicalEncoding { index: 0 }
            )
        });
        assert!(has_non_canonical);
    }

    #[test]
    fn decode_series_reports_first_bad_line_index() {
        let candles = generate_series(8, 3, aligned_start());
        let mut text = encode_series(&candles);
        text.push_str("bogus,line\n");
        text.push_str(&encode_candle(&candles[0]));
        let error = decode_series(&text).expect_err("bogus line must fail");
        assert_eq!(error.line_index, 3);
        assert!(!format!("{error}").is_empty());
        assert!(!format!("{}", CandleLineError::InvalidOhlc).is_empty());
    }
}
