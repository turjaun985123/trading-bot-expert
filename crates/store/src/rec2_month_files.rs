//! Monthly archive file naming and month sequence generation (Step 5).
//!
//! Step 5 extends recorded BTCUSDT 15m coverage to twelve UTC months,
//! December 2025 through November 2026 inclusive (365 days, 35,040
//! candles), from the Binance public archive, which publishes one monthly
//! kline file plus `.CHECKSUM` companion per symbol/interval, e.g.
//! `data/spot/monthly/klines/BTCUSDT/15m/BTCUSDT-15m-2025-12.zip`.
//!
//! Pure naming/sequence logic: no network or file I/O, no checksum
//! verification, nothing about price behaviour. A correctly named file is
//! not thereby proven to exist or to be complete; the caller owns fetching
//! and verification. Nothing here places orders or needs keys.

/// Symbol of the Step 5 recorded dataset.
pub const STEP5_SYMBOL: &str = "BTCUSDT";

/// Kline interval of the Step 5 recorded dataset.
pub const STEP5_INTERVAL: &str = "15m";

/// First month of the Step 5 range: December 2025.
pub const STEP5_FIRST_MONTH: YearMonth = YearMonth {
    year: 2025,
    month: 12,
};

/// Last month of the Step 5 range: November 2026.
pub const STEP5_LAST_MONTH: YearMonth = YearMonth {
    year: 2026,
    month: 11,
};

/// Number of months in the Step 5 range (Dec 2025..=Nov 2026).
pub const STEP5_MONTH_COUNT: usize = 12;

/// Fifteen-minute candles in one full UTC day.
pub const CANDLES_PER_DAY_15M: usize = 96;

/// Candles in the complete Step 5 dataset: `365 * 96`.
pub const STEP5_EXPECTED_CANDLES: usize = 35_040;

/// Archive directory prefix for monthly spot klines, relative to the
/// public archive root.
pub const MONTHLY_KLINES_PREFIX: &str = "data/spot/monthly/klines";

/// Longest month sequence [`month_sequence`] will generate, guarding
/// against accidental unbounded ranges (100 years of months).
pub const MAX_SEQUENCE_MONTHS: usize = 1200;

/// Intervals the public archive publishes monthly kline files for.
pub const KNOWN_INTERVALS: [&str; 16] = [
    "1s", "1m", "3m", "5m", "15m", "30m", "1h", "2h", "4h", "6h", "8h", "12h", "1d", "3d", "1w",
    "1mo",
];

/// A UTC calendar month, ordered chronologically by `(year, month)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct YearMonth {
    pub year: i32,
    pub month: u32,
}

impl YearMonth {
    /// Create a month, returning `None` when `month` is outside `1..=12`
    /// or `year` is outside the four-digit range the archive names use.
    pub fn new(year: i32, month: u32) -> Option<Self> {
        if (1..=12).contains(&month) && (1000..=9999).contains(&year) {
            Some(Self { year, month })
        } else {
            None
        }
    }

    /// Stable `YYYY-MM` label, e.g. `2025-12`.
    pub fn label(self) -> String {
        format!("{:04}-{:02}", self.year, self.month)
    }

    /// Parse a strict `YYYY-MM` label; anything else returns `None`.
    pub fn parse_label(text: &str) -> Option<Self> {
        let (year, month) = text.split_once('-')?;
        if year.len() != 4 || month.len() != 2 {
            return None;
        }
        if !year.bytes().all(|b| b.is_ascii_digit()) || !month.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        Self::new(year.parse().ok()?, month.parse().ok()?)
    }

    /// The following calendar month, rolling December into January.
    pub fn next(self) -> Self {
        self.add_months(1)
    }

    /// The preceding calendar month, rolling January into December.
    pub fn prev(self) -> Self {
        self.add_months(-1)
    }

    /// Shift by `offset` months (negative shifts go backwards).
    pub fn add_months(self, offset: i32) -> Self {
        let total = self.year * 12 + (self.month as i32 - 1) + offset;
        Self {
            year: total.div_euclid(12),
            month: (total.rem_euclid(12) + 1) as u32,
        }
    }

    /// Signed number of months from `self` to `other`
    /// (positive when `other` is later).
    pub fn months_until(self, other: Self) -> i32 {
        (other.year - self.year) * 12 + other.month as i32 - self.month as i32
    }

    /// Days in this month under Gregorian leap-year rules.
    pub fn days_in_month(self) -> u32 {
        match self.month {
            1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
            4 | 6 | 9 | 11 => 30,
            2 if is_leap_year(self.year) => 29,
            2 => 28,
            // Hand-built invalid months report zero rather than guessing.
            _ => 0,
        }
    }

    /// Candles in a complete month of 15m data: `days_in_month * 96`.
    pub fn expected_15m_candles(self) -> usize {
        self.days_in_month() as usize * CANDLES_PER_DAY_15M
    }

    /// Whether this month lies inside the Step 5 range.
    pub fn is_step5_month(self) -> bool {
        self >= STEP5_FIRST_MONTH && self <= STEP5_LAST_MONTH
    }

    /// Zero-based position inside the Step 5 range (`0` = Dec 2025,
    /// `11` = Nov 2026), or `None` outside it.
    pub fn step5_index(self) -> Option<usize> {
        if self.is_step5_month() {
            Some(STEP5_FIRST_MONTH.months_until(self) as usize)
        } else {
            None
        }
    }
}

/// Whether `year` is a Gregorian leap year.
pub fn is_leap_year(year: i32) -> bool {
    (year % 4 == 0 && year % 100 != 0) || year % 400 == 0
}

/// Why an archive name or month sequence could not be built.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MonthFileError {
    /// Symbol was empty or not uppercase ASCII alphanumeric.
    InvalidSymbol,
    /// Interval is not one the archive publishes monthly files for.
    UnknownInterval,
    /// Sequence end precedes its start.
    EndBeforeStart,
    /// Sequence would exceed [`MAX_SEQUENCE_MONTHS`].
    SequenceTooLong,
}

impl MonthFileError {
    /// Stable, human-readable description of the failure.
    pub fn message(self) -> &'static str {
        match self {
            MonthFileError::InvalidSymbol => {
                "symbol must be non-empty uppercase ASCII alphanumeric"
            }
            MonthFileError::UnknownInterval => "interval is not a known archive interval",
            MonthFileError::EndBeforeStart => "sequence end precedes its start",
            MonthFileError::SequenceTooLong => "month sequence exceeds the maximum length",
        }
    }
}

impl std::fmt::Display for MonthFileError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.message())
    }
}

impl std::error::Error for MonthFileError {}

/// Whether `symbol` is a plausible archive symbol such as `BTCUSDT`.
pub fn is_valid_symbol(symbol: &str) -> bool {
    !symbol.is_empty()
        && symbol
            .bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
}

/// Whether `interval` is one the archive publishes monthly files for.
pub fn is_known_interval(interval: &str) -> bool {
    KNOWN_INTERVALS.contains(&interval)
}

/// One monthly archive file and its checksum companion.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MonthArchiveFile {
    pub symbol: String,
    pub interval: String,
    pub month: YearMonth,
    /// File name only, e.g. `BTCUSDT-15m-2025-12.zip`.
    pub zip_name: String,
    /// Checksum file name, e.g. `BTCUSDT-15m-2025-12.zip.CHECKSUM`.
    pub checksum_name: String,
    /// Path relative to the archive root, using `/` separators.
    pub relative_path: String,
    /// Checksum path relative to the archive root.
    pub checksum_relative_path: String,
}

impl MonthArchiveFile {
    /// Days in this file's month.
    pub fn days(&self) -> u32 {
        self.month.days_in_month()
    }

    /// Candles a complete 15m file for this month should contain.
    /// Meaningful only when `interval` is `15m`.
    pub fn expected_15m_candles(&self) -> usize {
        self.month.expected_15m_candles()
    }
}

/// Build the archive file descriptor for one symbol/interval/month.
pub fn archive_file(
    symbol: &str,
    interval: &str,
    month: YearMonth,
) -> Result<MonthArchiveFile, MonthFileError> {
    if !is_valid_symbol(symbol) {
        return Err(MonthFileError::InvalidSymbol);
    }
    if !is_known_interval(interval) {
        return Err(MonthFileError::UnknownInterval);
    }
    let zip_name = format!("{symbol}-{interval}-{}.zip", month.label());
    let checksum_name = format!("{zip_name}.CHECKSUM");
    let dir = format!("{MONTHLY_KLINES_PREFIX}/{symbol}/{interval}");
    Ok(MonthArchiveFile {
        symbol: symbol.to_string(),
        interval: interval.to_string(),
        month,
        relative_path: format!("{dir}/{zip_name}"),
        checksum_relative_path: format!("{dir}/{checksum_name}"),
        zip_name,
        checksum_name,
    })
}

/// Parse an archive zip file name back into `(symbol, interval, month)`.
///
/// Strict: exactly `SYMBOL-INTERVAL-YYYY-MM.zip` with a valid symbol, a
/// known interval, and zero-padded year/month. Paths are not accepted;
/// pass the final file name only.
pub fn parse_archive_zip_name(name: &str) -> Option<(String, String, YearMonth)> {
    let stem = name.strip_suffix(".zip")?;
    let mut parts = stem.split('-');
    let symbol = parts.next()?;
    let interval = parts.next()?;
    let year = parts.next()?;
    let month = parts.next()?;
    if parts.next().is_some() {
        return None;
    }
    if !is_valid_symbol(symbol) || !is_known_interval(interval) {
        return None;
    }
    let month = YearMonth::parse_label(&format!("{year}-{month}"))?;
    Some((symbol.to_string(), interval.to_string(), month))
}

/// Every month from `start` to `end` inclusive, in chronological order.
pub fn month_sequence(start: YearMonth, end: YearMonth) -> Result<Vec<YearMonth>, MonthFileError> {
    let span = start.months_until(end);
    if span < 0 {
        return Err(MonthFileError::EndBeforeStart);
    }
    let count = span as usize + 1;
    if count > MAX_SEQUENCE_MONTHS {
        return Err(MonthFileError::SequenceTooLong);
    }
    Ok((0..count).map(|i| start.add_months(i as i32)).collect())
}

/// The twelve Step 5 months, Dec 2025 through Nov 2026.
pub fn step5_months() -> Vec<YearMonth> {
    // The constant range is valid and short, so this cannot fail.
    month_sequence(STEP5_FIRST_MONTH, STEP5_LAST_MONTH).unwrap_or_default()
}

/// Archive descriptors for every month in `months`, in input order.
pub fn archive_files(
    symbol: &str,
    interval: &str,
    months: &[YearMonth],
) -> Result<Vec<MonthArchiveFile>, MonthFileError> {
    months
        .iter()
        .map(|month| archive_file(symbol, interval, *month))
        .collect()
}

/// The twelve Step 5 archive files for BTCUSDT 15m, chronological.
pub fn step5_archive_files() -> Vec<MonthArchiveFile> {
    archive_files(STEP5_SYMBOL, STEP5_INTERVAL, &step5_months()).unwrap_or_default()
}

/// Total expected 15m candles across `months` if every month is complete.
pub fn total_expected_15m_candles(months: &[YearMonth]) -> usize {
    months.iter().map(|m| m.expected_15m_candles()).sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ym(year: i32, month: u32) -> YearMonth {
        YearMonth::new(year, month).expect("valid test month")
    }

    #[test]
    fn step5_sequence_is_twelve_months_across_year_boundary() {
        let months = step5_months();
        assert_eq!(months.len(), STEP5_MONTH_COUNT);
        assert_eq!(months.first(), Some(&ym(2025, 12)));
        assert_eq!(months.last(), Some(&ym(2026, 11)));
        assert_eq!(months[1], ym(2026, 1));
        for pair in months.windows(2) {
            assert_eq!(pair[0].next(), pair[1]);
            assert!(pair[0] < pair[1]);
        }
    }

    #[test]
    fn step5_totals_match_365_days_and_35040_candles() {
        let months = step5_months();
        let days: u32 = months.iter().map(|m| m.days_in_month()).sum();
        assert_eq!(days, 365);
        assert_eq!(total_expected_15m_candles(&months), STEP5_EXPECTED_CANDLES);
        assert_eq!(STEP5_EXPECTED_CANDLES, 35_040);
        assert_eq!(ym(2026, 2).days_in_month(), 28);
        assert_eq!(ym(2024, 2).days_in_month(), 29);
        assert_eq!(ym(2025, 12).step5_index(), Some(0));
        assert_eq!(ym(2026, 12).step5_index(), None);
    }

    #[test]
    fn archive_names_and_paths_follow_archive_layout() {
        let file = archive_file("BTCUSDT", "15m", ym(2025, 12)).expect("valid file");
        assert_eq!(file.zip_name, "BTCUSDT-15m-2025-12.zip");
        assert_eq!(file.checksum_name, "BTCUSDT-15m-2025-12.zip.CHECKSUM");
        assert_eq!(
            file.relative_path,
            "data/spot/monthly/klines/BTCUSDT/15m/BTCUSDT-15m-2025-12.zip"
        );
        assert_eq!(
            file.checksum_relative_path,
            "data/spot/monthly/klines/BTCUSDT/15m/BTCUSDT-15m-2025-12.zip.CHECKSUM"
        );
        assert_eq!(file.days(), 31);
        assert_eq!(file.expected_15m_candles(), 31 * 96);
    }

    #[test]
    fn step5_files_run_dec2025_to_nov2026() {
        let files = step5_archive_files();
        assert_eq!(files.len(), 12);
        assert_eq!(files[0].zip_name, "BTCUSDT-15m-2025-12.zip");
        assert_eq!(files[11].zip_name, "BTCUSDT-15m-2026-11.zip");
        let total: usize = files.iter().map(|f| f.expected_15m_candles()).sum();
        assert_eq!(total, STEP5_EXPECTED_CANDLES);
    }

    #[test]
    fn zip_name_round_trips_through_parser() {
        for file in step5_archive_files() {
            let parsed = parse_archive_zip_name(&file.zip_name).expect("round trip");
            assert_eq!(parsed.0, "BTCUSDT");
            assert_eq!(parsed.1, "15m");
            assert_eq!(parsed.2, file.month);
        }
    }

    #[test]
    fn parser_rejects_malformed_names() {
        for bad in [
            "BTCUSDT-15m-2025-12.zip.CHECKSUM",
            "BTCUSDT-15m-2025-13.zip",
            "BTCUSDT-15m-2025-1.zip",
            "btcusdt-15m-2025-12.zip",
            "BTCUSDT-7m-2025-12.zip",
            "BTCUSDT-15m-2025-12.csv",
            "data/BTCUSDT-15m-2025-12.zip",
            "BTCUSDT-15m-2025.zip",
            "",
        ] {
            assert_eq!(parse_archive_zip_name(bad), None, "accepted {bad}");
        }
    }

    #[test]
    fn month_arithmetic_crosses_years_both_ways() {
        assert_eq!(ym(2025, 12).next(), ym(2026, 1));
        assert_eq!(ym(2026, 1).prev(), ym(2025, 12));
        assert_eq!(ym(2025, 12).add_months(11), ym(2026, 11));
        assert_eq!(ym(2026, 11).add_months(-11), ym(2025, 12));
        assert_eq!(ym(2025, 12).months_until(ym(2026, 11)), 11);
        assert_eq!(ym(2026, 11).months_until(ym(2025, 12)), -11);
    }

    #[test]
    fn labels_parse_strictly() {
        assert_eq!(ym(2025, 12).label(), "2025-12");
        assert_eq!(YearMonth::parse_label("2026-11"), Some(ym(2026, 11)));
        for bad in [
            "2026-1", "26-11", "2026-13", "2026-00", "2026/11", "abcd-ef",
        ] {
            assert_eq!(YearMonth::parse_label(bad), None, "accepted {bad}");
        }
        assert_eq!(YearMonth::new(2026, 0), None);
        assert_eq!(YearMonth::new(2026, 13), None);
    }

    #[test]
    fn sequence_errors_are_reported_not_panicked() {
        assert_eq!(
            month_sequence(ym(2026, 11), ym(2025, 12)),
            Err(MonthFileError::EndBeforeStart)
        );
        assert_eq!(
            month_sequence(ym(2000, 1), ym(2101, 1)),
            Err(MonthFileError::SequenceTooLong)
        );
        let single = month_sequence(ym(2026, 6), ym(2026, 6)).expect("single month");
        assert_eq!(single, vec![ym(2026, 6)]);
    }

    #[test]
    fn invalid_symbol_and_interval_are_rejected() {
        assert_eq!(
            archive_file("btcusdt", "15m", ym(2025, 12)),
            Err(MonthFileError::InvalidSymbol)
        );
        assert_eq!(
            archive_file("", "15m", ym(2025, 12)),
            Err(MonthFileError::InvalidSymbol)
        );
        assert_eq!(
            archive_file("BTCUSDT", "7m", ym(2025, 12)),
            Err(MonthFileError::UnknownInterval)
        );
        assert!(is_valid_symbol("BTCUSDT"));
        assert!(!is_valid_symbol("BTC-USDT"));
        assert!(is_known_interval("15m"));
        assert!(!is_known_interval("15M"));
    }
}
