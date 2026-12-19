//! Fixed-size binary encoding for one stored candle row.
//!
//! The format is deliberately small, stable, and dependency-free so candle
//! files can be appended, memory-mapped by callers, or scanned record by
//! record without a parser. Every record is exactly [`RECORD_LEN`] bytes:
//!
//! | Offset | Size | Field |
//! | --- | --- | --- |
//! | 0 | 1 | format version ([`CURRENT_VERSION`]) |
//! | 1 | 1 | flags (bit 0 = candle is closed) |
//! | 2 | 2 | CRC-16/CCITT-FALSE checksum, little-endian |
//! | 4 | 8 | open time, milliseconds since epoch, `i64` little-endian |
//! | 12 | 8 | close time, milliseconds since epoch, `i64` little-endian |
//! | 20 | 8 | open price, `f64` bits little-endian |
//! | 28 | 8 | high price, `f64` bits little-endian |
//! | 36 | 8 | low price, `f64` bits little-endian |
//! | 44 | 8 | close price, `f64` bits little-endian |
//! | 52 | 8 | base-asset volume, `f64` bits little-endian |
//! | 60 | 8 | quote-asset volume, `f64` bits little-endian |
//! | 68 | 8 | number of trades, `u64` little-endian |
//! | 76 | 8 | taker-buy base volume, `f64` bits little-endian |
//! | 84 | 8 | taker-buy quote volume, `f64` bits little-endian |
//!
//! The checksum covers the whole record with the checksum field itself
//! treated as zero. Decoding never panics on empty, short, or malformed
//! input: every failure is reported as a [`BinaryError`]. This module is
//! pure logic only; it performs no network or file I/O and holds no keys.

use std::fmt;

/// The only record format version this module writes and reads.
pub const CURRENT_VERSION: u8 = 1;

/// Total fixed size of one encoded candle record, in bytes.
pub const RECORD_LEN: usize = 92;

/// Size of the version/flags/checksum header, in bytes.
pub const HEADER_LEN: usize = 4;

/// Offset of the version byte within a record.
pub const OFFSET_VERSION: usize = 0;

/// Offset of the flags byte within a record.
pub const OFFSET_FLAGS: usize = 1;

/// Offset of the two-byte checksum within a record.
pub const OFFSET_CHECKSUM: usize = 2;

/// Offset of the open-time field within a record.
pub const OFFSET_OPEN_TIME_MS: usize = 4;

/// Offset of the close-time field within a record.
pub const OFFSET_CLOSE_TIME_MS: usize = 12;

/// Offset of the open-price field within a record.
pub const OFFSET_OPEN: usize = 20;

/// Offset of the high-price field within a record.
pub const OFFSET_HIGH: usize = 28;

/// Offset of the low-price field within a record.
pub const OFFSET_LOW: usize = 36;

/// Offset of the close-price field within a record.
pub const OFFSET_CLOSE: usize = 44;

/// Offset of the base-volume field within a record.
pub const OFFSET_VOLUME: usize = 52;

/// Offset of the quote-volume field within a record.
pub const OFFSET_QUOTE_VOLUME: usize = 60;

/// Offset of the trade-count field within a record.
pub const OFFSET_TRADES: usize = 68;

/// Offset of the taker-buy base-volume field within a record.
pub const OFFSET_TAKER_BUY_BASE: usize = 76;

/// Offset of the taker-buy quote-volume field within a record.
pub const OFFSET_TAKER_BUY_QUOTE: usize = 84;

/// Flag bit marking a candle whose interval has fully closed.
pub const FLAG_CLOSED: u8 = 0b0000_0001;

/// Mask of all flag bits defined by the current format version.
pub const KNOWN_FLAGS: u8 = FLAG_CLOSED;

/// One candle row as stored by the candle store.
///
/// Prices and volumes are plain `f64` values; [`validate`] enforces the
/// invariants (finite, positive prices, `low <= open/close <= high`,
/// non-negative volumes, ordered timestamps) before encoding and after
/// decoding, so a corrupted record cannot smuggle in a nonsensical row.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct CandleRow {
    /// Interval start, milliseconds since the Unix epoch.
    pub open_time_ms: i64,
    /// Interval end, milliseconds since the Unix epoch.
    pub close_time_ms: i64,
    /// First traded price in the interval.
    pub open: f64,
    /// Highest traded price in the interval.
    pub high: f64,
    /// Lowest traded price in the interval.
    pub low: f64,
    /// Last traded price in the interval.
    pub close: f64,
    /// Traded volume in base-asset units.
    pub volume: f64,
    /// Traded volume in quote-asset units.
    pub quote_volume: f64,
    /// Number of trades in the interval.
    pub trades: u64,
    /// Taker-buy volume in base-asset units.
    pub taker_buy_base: f64,
    /// Taker-buy volume in quote-asset units.
    pub taker_buy_quote: f64,
    /// Whether the interval has fully closed.
    pub is_closed: bool,
}

/// Everything that can go wrong encoding or decoding a candle record.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinaryError {
    /// The input slice was empty where a record was required.
    EmptyInput,
    /// The input slice was shorter than one record.
    TooShort {
        /// Bytes required for one record.
        expected: usize,
        /// Bytes actually supplied.
        actual: usize,
    },
    /// An exact decode was given more bytes than one record.
    TrailingBytes {
        /// Bytes required for one record.
        expected: usize,
        /// Bytes actually supplied.
        actual: usize,
    },
    /// The record's version byte is not understood by this module.
    UnsupportedVersion {
        /// Version byte found in the record.
        found: u8,
        /// Version this module supports.
        supported: u8,
    },
    /// The record carries flag bits this version does not define.
    InvalidFlags {
        /// Flags byte found in the record.
        flags: u8,
    },
    /// The stored checksum does not match the record contents.
    ChecksumMismatch {
        /// Checksum stored in the record header.
        stored: u16,
        /// Checksum computed over the record contents.
        computed: u16,
    },
    /// A field value violates the candle invariants.
    InvalidField {
        /// Name of the offending field.
        field: &'static str,
    },
    /// The caller's output buffer cannot hold one record.
    OutputTooSmall {
        /// Bytes required for one record.
        expected: usize,
        /// Bytes available in the output buffer.
        actual: usize,
    },
    /// A batch byte length is not a whole number of records.
    LengthNotMultiple {
        /// Size of one record.
        record_len: usize,
        /// Byte length actually supplied.
        actual: usize,
    },
    /// A batch size computation overflowed `usize`.
    CapacityOverflow,
}

impl fmt::Display for BinaryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            BinaryError::EmptyInput => write!(f, "empty input, expected a candle record"),
            BinaryError::TooShort { expected, actual } => {
                write!(
                    f,
                    "record too short: expected {expected} bytes, got {actual}"
                )
            }
            BinaryError::TrailingBytes { expected, actual } => {
                write!(f, "trailing bytes: expected {expected} bytes, got {actual}")
            }
            BinaryError::UnsupportedVersion { found, supported } => {
                write!(
                    f,
                    "unsupported record version {found}, supported is {supported}"
                )
            }
            BinaryError::InvalidFlags { flags } => {
                write!(f, "invalid record flags {flags:#010b}")
            }
            BinaryError::ChecksumMismatch { stored, computed } => {
                write!(
                    f,
                    "checksum mismatch: stored {stored:#06x}, computed {computed:#06x}"
                )
            }
            BinaryError::InvalidField { field } => write!(f, "invalid candle field: {field}"),
            BinaryError::OutputTooSmall { expected, actual } => {
                write!(
                    f,
                    "output too small: expected {expected} bytes, got {actual}"
                )
            }
            BinaryError::LengthNotMultiple { record_len, actual } => {
                write!(
                    f,
                    "length {actual} is not a multiple of record size {record_len}"
                )
            }
            BinaryError::CapacityOverflow => write!(f, "batch capacity overflow"),
        }
    }
}

impl std::error::Error for BinaryError {}

/// A synthetic, testnet-shaped example candle (15-minute interval).
///
/// The values are illustrative only; they are not market data and imply
/// nothing about future prices.
pub fn sample_candle() -> CandleRow {
    CandleRow {
        open_time_ms: 1_700_000_100_000,
        close_time_ms: 1_700_000_999_999,
        open: 67_000.0,
        high: 67_250.5,
        low: 66_900.25,
        close: 67_180.75,
        volume: 123.456,
        quote_volume: 8_281_234.5,
        trades: 4_321,
        taker_buy_base: 65.25,
        taker_buy_quote: 4_380_000.0,
        is_closed: true,
    }
}

/// Returns `true` when `version` is a record version this module reads.
pub fn is_supported_version(version: u8) -> bool {
    version == CURRENT_VERSION
}

/// Reads the version byte of a record, if the slice is non-empty.
pub fn peek_version(bytes: &[u8]) -> Option<u8> {
    bytes.get(OFFSET_VERSION).copied()
}

/// Reads the flags byte of a record, if the slice is long enough.
pub fn peek_flags(bytes: &[u8]) -> Option<u8> {
    bytes.get(OFFSET_FLAGS).copied()
}

/// Reads the stored checksum of a record, if the slice is long enough.
pub fn peek_checksum(bytes: &[u8]) -> Option<u16> {
    let raw = bytes.get(OFFSET_CHECKSUM..OFFSET_CHECKSUM + 2)?;
    let pair: [u8; 2] = raw.try_into().ok()?;
    Some(u16::from_le_bytes(pair))
}

/// Number of whole records in `byte_len`, or `None` if it is not a
/// multiple of [`RECORD_LEN`].
pub fn record_count(byte_len: usize) -> Option<usize> {
    if byte_len.is_multiple_of(RECORD_LEN) {
        Some(byte_len / RECORD_LEN)
    } else {
        None
    }
}

/// Computes the CRC-16/CCITT-FALSE checksum of a record.
///
/// The checksum field itself is treated as zero, matching how records are
/// written. Returns `None` when the slice holds less than one record;
/// bytes beyond the first record are ignored.
pub fn compute_checksum(bytes: &[u8]) -> Option<u16> {
    let record = bytes.get(..RECORD_LEN)?;
    let mut crc: u16 = 0xFFFF;
    for (index, byte) in record.iter().enumerate() {
        let value = if index == OFFSET_CHECKSUM || index == OFFSET_CHECKSUM + 1 {
            0
        } else {
            *byte
        };
        crc ^= u16::from(value) << 8;
        for _ in 0..8 {
            if crc & 0x8000 != 0 {
                crc = (crc << 1) ^ 0x1021;
            } else {
                crc <<= 1;
            }
        }
    }
    Some(crc)
}

/// Checks the candle invariants that encoding and decoding both enforce.
pub fn validate(row: &CandleRow) -> Result<(), BinaryError> {
    if row.open_time_ms < 0 {
        return Err(BinaryError::InvalidField {
            field: "open_time_ms",
        });
    }
    if row.close_time_ms < row.open_time_ms {
        return Err(BinaryError::InvalidField {
            field: "close_time_ms",
        });
    }
    for (field, price) in [
        ("open", row.open),
        ("high", row.high),
        ("low", row.low),
        ("close", row.close),
    ] {
        if !price.is_finite() || price <= 0.0 {
            return Err(BinaryError::InvalidField { field });
        }
    }
    if row.high < row.low || row.high < row.open || row.high < row.close {
        return Err(BinaryError::InvalidField { field: "high" });
    }
    if row.low > row.open || row.low > row.close {
        return Err(BinaryError::InvalidField { field: "low" });
    }
    for (field, volume) in [
        ("volume", row.volume),
        ("quote_volume", row.quote_volume),
        ("taker_buy_base", row.taker_buy_base),
        ("taker_buy_quote", row.taker_buy_quote),
    ] {
        if !volume.is_finite() || volume < 0.0 {
            return Err(BinaryError::InvalidField { field });
        }
    }
    if exceeds(row.taker_buy_base, row.volume) {
        return Err(BinaryError::InvalidField {
            field: "taker_buy_base",
        });
    }
    if exceeds(row.taker_buy_quote, row.quote_volume) {
        return Err(BinaryError::InvalidField {
            field: "taker_buy_quote",
        });
    }
    Ok(())
}

/// Returns `true` when `part` exceeds `whole` by more than rounding slack.
pub fn exceeds(part: f64, whole: f64) -> bool {
    part > whole + whole.abs() * 1e-9 + 1e-9
}

/// Reads a little-endian `i64` at `offset`, or `None` if out of bounds.
pub fn read_i64(bytes: &[u8], offset: usize) -> Option<i64> {
    let end = offset.checked_add(8)?;
    let raw = bytes.get(offset..end)?;
    let chunk: [u8; 8] = raw.try_into().ok()?;
    Some(i64::from_le_bytes(chunk))
}

/// Reads a little-endian `u64` at `offset`, or `None` if out of bounds.
pub fn read_u64(bytes: &[u8], offset: usize) -> Option<u64> {
    let end = offset.checked_add(8)?;
    let raw = bytes.get(offset..end)?;
    let chunk: [u8; 8] = raw.try_into().ok()?;
    Some(u64::from_le_bytes(chunk))
}

/// Reads a little-endian `f64` at `offset`, or `None` if out of bounds.
pub fn read_f64(bytes: &[u8], offset: usize) -> Option<f64> {
    read_u64(bytes, offset).map(f64::from_bits)
}

/// Writes a little-endian `i64` at `offset`; returns `false` if it does
/// not fit in the buffer.
pub fn write_i64(bytes: &mut [u8], offset: usize, value: i64) -> bool {
    write_u64(bytes, offset, value as u64)
}

/// Writes a little-endian `u64` at `offset`; returns `false` if it does
/// not fit in the buffer.
pub fn write_u64(bytes: &mut [u8], offset: usize, value: u64) -> bool {
    let Some(end) = offset.checked_add(8) else {
        return false;
    };
    let Some(slot) = bytes.get_mut(offset..end) else {
        return false;
    };
    slot.copy_from_slice(&value.to_le_bytes());
    true
}

/// Writes a little-endian `f64` at `offset`; returns `false` if it does
/// not fit in the buffer.
pub fn write_f64(bytes: &mut [u8], offset: usize, value: f64) -> bool {
    write_u64(bytes, offset, value.to_bits())
}

/// Encodes one candle row into a fixed-size record.
///
/// Fails with [`BinaryError::InvalidField`] when the row violates the
/// invariants checked by [`validate`].
pub fn encode(row: &CandleRow) -> Result<[u8; RECORD_LEN], BinaryError> {
    validate(row)?;
    let mut record = [0u8; RECORD_LEN];
    record[OFFSET_VERSION] = CURRENT_VERSION;
    record[OFFSET_FLAGS] = if row.is_closed { FLAG_CLOSED } else { 0 };
    write_i64(&mut record, OFFSET_OPEN_TIME_MS, row.open_time_ms);
    write_i64(&mut record, OFFSET_CLOSE_TIME_MS, row.close_time_ms);
    write_f64(&mut record, OFFSET_OPEN, row.open);
    write_f64(&mut record, OFFSET_HIGH, row.high);
    write_f64(&mut record, OFFSET_LOW, row.low);
    write_f64(&mut record, OFFSET_CLOSE, row.close);
    write_f64(&mut record, OFFSET_VOLUME, row.volume);
    write_f64(&mut record, OFFSET_QUOTE_VOLUME, row.quote_volume);
    write_u64(&mut record, OFFSET_TRADES, row.trades);
    write_f64(&mut record, OFFSET_TAKER_BUY_BASE, row.taker_buy_base);
    write_f64(&mut record, OFFSET_TAKER_BUY_QUOTE, row.taker_buy_quote);
    let checksum = compute_checksum(&record).unwrap_or(0);
    record[OFFSET_CHECKSUM..OFFSET_CHECKSUM + 2].copy_from_slice(&checksum.to_le_bytes());
    Ok(record)
}

/// Encodes one candle row into the start of `out`.
///
/// Returns the number of bytes written (always [`RECORD_LEN`] on success).
/// Bytes beyond the record are left untouched.
pub fn encode_into(row: &CandleRow, out: &mut [u8]) -> Result<usize, BinaryError> {
    if out.len() < RECORD_LEN {
        return Err(BinaryError::OutputTooSmall {
            expected: RECORD_LEN,
            actual: out.len(),
        });
    }
    let record = encode(row)?;
    out[..RECORD_LEN].copy_from_slice(&record);
    Ok(RECORD_LEN)
}

/// Decodes exactly one record; trailing bytes are an error.
pub fn decode(bytes: &[u8]) -> Result<CandleRow, BinaryError> {
    if bytes.is_empty() {
        return Err(BinaryError::EmptyInput);
    }
    if bytes.len() > RECORD_LEN {
        return Err(BinaryError::TrailingBytes {
            expected: RECORD_LEN,
            actual: bytes.len(),
        });
    }
    decode_prefix(bytes).map(|(row, _consumed)| row)
}

/// Decodes the first record in `bytes`, returning it with the number of
/// bytes consumed (always [`RECORD_LEN`] on success), so callers can walk
/// a concatenated record stream.
pub fn decode_prefix(bytes: &[u8]) -> Result<(CandleRow, usize), BinaryError> {
    if bytes.is_empty() {
        return Err(BinaryError::EmptyInput);
    }
    if bytes.len() < RECORD_LEN {
        return Err(BinaryError::TooShort {
            expected: RECORD_LEN,
            actual: bytes.len(),
        });
    }
    let version = peek_version(bytes).unwrap_or(0);
    if !is_supported_version(version) {
        return Err(BinaryError::UnsupportedVersion {
            found: version,
            supported: CURRENT_VERSION,
        });
    }
    let flags = peek_flags(bytes).unwrap_or(0);
    if flags & !KNOWN_FLAGS != 0 {
        return Err(BinaryError::InvalidFlags { flags });
    }
    let stored = peek_checksum(bytes).unwrap_or(0);
    let computed = compute_checksum(bytes).unwrap_or(0);
    if stored != computed {
        return Err(BinaryError::ChecksumMismatch { stored, computed });
    }
    let too_short = BinaryError::TooShort {
        expected: RECORD_LEN,
        actual: bytes.len(),
    };
    let row = CandleRow {
        open_time_ms: read_i64(bytes, OFFSET_OPEN_TIME_MS).ok_or(too_short)?,
        close_time_ms: read_i64(bytes, OFFSET_CLOSE_TIME_MS).ok_or(too_short)?,
        open: read_f64(bytes, OFFSET_OPEN).ok_or(too_short)?,
        high: read_f64(bytes, OFFSET_HIGH).ok_or(too_short)?,
        low: read_f64(bytes, OFFSET_LOW).ok_or(too_short)?,
        close: read_f64(bytes, OFFSET_CLOSE).ok_or(too_short)?,
        volume: read_f64(bytes, OFFSET_VOLUME).ok_or(too_short)?,
        quote_volume: read_f64(bytes, OFFSET_QUOTE_VOLUME).ok_or(too_short)?,
        trades: read_u64(bytes, OFFSET_TRADES).ok_or(too_short)?,
        taker_buy_base: read_f64(bytes, OFFSET_TAKER_BUY_BASE).ok_or(too_short)?,
        taker_buy_quote: read_f64(bytes, OFFSET_TAKER_BUY_QUOTE).ok_or(too_short)?,
        is_closed: flags & FLAG_CLOSED != 0,
    };
    validate(&row)?;
    Ok((row, RECORD_LEN))
}

/// Encodes a batch of rows as concatenated fixed-size records.
pub fn encode_many(rows: &[CandleRow]) -> Result<Vec<u8>, BinaryError> {
    rows.len()
        .checked_mul(RECORD_LEN)
        .ok_or(BinaryError::CapacityOverflow)?;
    let mut out = Vec::new();
    for row in rows {
        out.extend_from_slice(&encode(row)?);
    }
    Ok(out)
}

/// Decodes a batch of concatenated records. An empty slice decodes to an
/// empty batch; any other length must be a multiple of [`RECORD_LEN`].
pub fn decode_many(bytes: &[u8]) -> Result<Vec<CandleRow>, BinaryError> {
    if record_count(bytes.len()).is_none() {
        return Err(BinaryError::LengthNotMultiple {
            record_len: RECORD_LEN,
            actual: bytes.len(),
        });
    }
    let mut rows = Vec::new();
    for chunk in bytes.as_chunks::<RECORD_LEN>().0 {
        rows.push(decode(chunk)?);
    }
    Ok(rows)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_same_bits(left: &CandleRow, right: &CandleRow) {
        assert_eq!(left.open_time_ms, right.open_time_ms);
        assert_eq!(left.close_time_ms, right.close_time_ms);
        assert_eq!(left.open.to_bits(), right.open.to_bits());
        assert_eq!(left.high.to_bits(), right.high.to_bits());
        assert_eq!(left.low.to_bits(), right.low.to_bits());
        assert_eq!(left.close.to_bits(), right.close.to_bits());
        assert_eq!(left.volume.to_bits(), right.volume.to_bits());
        assert_eq!(left.quote_volume.to_bits(), right.quote_volume.to_bits());
        assert_eq!(left.trades, right.trades);
        assert_eq!(
            left.taker_buy_base.to_bits(),
            right.taker_buy_base.to_bits()
        );
        assert_eq!(
            left.taker_buy_quote.to_bits(),
            right.taker_buy_quote.to_bits()
        );
        assert_eq!(left.is_closed, right.is_closed);
    }

    #[test]
    fn round_trip_preserves_every_field_exactly() {
        let row = sample_candle();
        let record = encode(&row).expect("sample candle encodes");
        assert_eq!(record.len(), RECORD_LEN);
        assert_eq!(record[OFFSET_VERSION], CURRENT_VERSION);
        assert_eq!(record[OFFSET_FLAGS], FLAG_CLOSED);
        let decoded = decode(&record).expect("record decodes");
        assert_same_bits(&row, &decoded);
    }

    #[test]
    fn open_candle_clears_the_closed_flag() {
        let mut row = sample_candle();
        row.is_closed = false;
        let record = encode(&row).expect("open candle encodes");
        assert_eq!(record[OFFSET_FLAGS], 0);
        let decoded = decode(&record).expect("record decodes");
        assert!(!decoded.is_closed);
    }

    #[test]
    fn empty_and_short_inputs_are_errors_not_panics() {
        assert_eq!(decode(&[]), Err(BinaryError::EmptyInput));
        assert_eq!(
            decode(&[CURRENT_VERSION, 0, 0]),
            Err(BinaryError::TooShort {
                expected: RECORD_LEN,
                actual: 3,
            })
        );
        assert_eq!(peek_version(&[]), None);
        assert_eq!(compute_checksum(&[1, 2, 3]), None);
    }

    #[test]
    fn unsupported_version_is_rejected() {
        let mut record = encode(&sample_candle()).expect("encodes");
        record[OFFSET_VERSION] = CURRENT_VERSION + 1;
        assert_eq!(
            decode(&record),
            Err(BinaryError::UnsupportedVersion {
                found: CURRENT_VERSION + 1,
                supported: CURRENT_VERSION,
            })
        );
        assert!(!is_supported_version(0));
        assert!(is_supported_version(CURRENT_VERSION));
    }

    #[test]
    fn unknown_flag_bits_are_rejected() {
        let mut record = encode(&sample_candle()).expect("encodes");
        record[OFFSET_FLAGS] = 0b1000_0000;
        assert_eq!(
            decode(&record),
            Err(BinaryError::InvalidFlags { flags: 0b1000_0000 })
        );
    }

    #[test]
    fn tampered_payload_fails_the_checksum() {
        let mut record = encode(&sample_candle()).expect("encodes");
        record[OFFSET_CLOSE] ^= 0xFF;
        match decode(&record) {
            Err(BinaryError::ChecksumMismatch { stored, computed }) => {
                assert_ne!(stored, computed);
                assert_eq!(Some(stored), peek_checksum(&record));
            }
            other => panic!("expected checksum mismatch, got {other:?}"),
        }
    }

    #[test]
    fn exact_decode_rejects_trailing_bytes_but_prefix_consumes_one() {
        let row = sample_candle();
        let mut stream = encode(&row).expect("encodes").to_vec();
        stream.extend_from_slice(&encode(&row).expect("encodes"));
        assert_eq!(
            decode(&stream),
            Err(BinaryError::TrailingBytes {
                expected: RECORD_LEN,
                actual: RECORD_LEN * 2,
            })
        );
        let (first, consumed) = decode_prefix(&stream).expect("prefix decodes");
        assert_eq!(consumed, RECORD_LEN);
        assert_same_bits(&row, &first);
        let (second, _) = decode_prefix(&stream[consumed..]).expect("second decodes");
        assert_same_bits(&row, &second);
    }

    #[test]
    fn batch_round_trip_and_length_rules() {
        let mut second = sample_candle();
        second.open_time_ms += 900_000;
        second.close_time_ms += 900_000;
        second.is_closed = false;
        let rows = vec![sample_candle(), second];
        let bytes = encode_many(&rows).expect("batch encodes");
        assert_eq!(bytes.len(), RECORD_LEN * 2);
        assert_eq!(record_count(bytes.len()), Some(2));
        assert_eq!(record_count(bytes.len() + 1), None);
        let decoded = decode_many(&bytes).expect("batch decodes");
        assert_eq!(decoded.len(), 2);
        assert_same_bits(&rows[0], &decoded[0]);
        assert_same_bits(&rows[1], &decoded[1]);
        assert_eq!(decode_many(&[]).expect("empty batch"), Vec::new());
        assert_eq!(
            decode_many(&bytes[..RECORD_LEN + 1]),
            Err(BinaryError::LengthNotMultiple {
                record_len: RECORD_LEN,
                actual: RECORD_LEN + 1,
            })
        );
    }

    #[test]
    fn invalid_rows_are_refused_at_encode_time() {
        let mut row = sample_candle();
        row.high = row.low - 1.0;
        assert_eq!(
            encode(&row),
            Err(BinaryError::InvalidField { field: "high" })
        );

        let mut row = sample_candle();
        row.close = f64::NAN;
        assert_eq!(
            encode(&row),
            Err(BinaryError::InvalidField { field: "close" })
        );

        let mut row = sample_candle();
        row.volume = -1.0;
        assert_eq!(
            encode(&row),
            Err(BinaryError::InvalidField { field: "volume" })
        );

        let mut row = sample_candle();
        row.close_time_ms = row.open_time_ms - 1;
        assert_eq!(
            encode(&row),
            Err(BinaryError::InvalidField {
                field: "close_time_ms",
            })
        );
    }

    #[test]
    fn encode_into_checks_the_output_buffer() {
        let row = sample_candle();
        let mut small = [0u8; 16];
        assert_eq!(
            encode_into(&row, &mut small),
            Err(BinaryError::OutputTooSmall {
                expected: RECORD_LEN,
                actual: 16,
            })
        );
        let mut buffer = [0u8; RECORD_LEN + 4];
        let written = encode_into(&row, &mut buffer).expect("fits");
        assert_eq!(written, RECORD_LEN);
        assert_eq!(&buffer[RECORD_LEN..], &[0, 0, 0, 0]);
        let decoded = decode(&buffer[..RECORD_LEN]).expect("decodes");
        assert_same_bits(&row, &decoded);
    }

    #[test]
    fn field_readers_and_writers_respect_bounds() {
        let mut buffer = [0u8; 8];
        assert!(write_i64(&mut buffer, 0, -42));
        assert_eq!(read_i64(&buffer, 0), Some(-42));
        assert!(!write_u64(&mut buffer, 1, 7));
        assert_eq!(read_u64(&buffer, 1), None);
        assert_eq!(read_f64(&buffer, usize::MAX), None);
        assert!(!write_f64(&mut buffer, usize::MAX, 1.0));
    }
}
