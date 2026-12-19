//! Microsecond vs millisecond timestamp detection for Binance archives.
//!
//! Archive kline files have not always used one unit: older files use
//! milliseconds (13 digits in this era), newer ones may use
//! microseconds (16 digits). The Step 5 recorded BTCUSDT 15m dataset
//! (2025-12-01..2026-11-30) spans 12 monthly files, so a unit change
//! between months is a real hazard: a microsecond value read as
//! milliseconds breaks the 900,000 ms grid and corrupts walk-forward
//! fold boundaries if not caught at ingest. This module detects units
//! by magnitude, converts exactly (refusing sub-millisecond
//! remainders), normalises mixed series, and checks grid alignment.
//! Detection is a heuristic, not proof: out-of-window values are
//! [`TsUnit::Unknown`], never guessed. No profitability claim.

/// Microseconds in one millisecond.
pub const US_PER_MS: i64 = 1_000;
/// Grid step in milliseconds for 15-minute bars.
pub const GRID_15M_MS: i64 = 900_000;
/// Grid step in microseconds for 15-minute bars.
pub const GRID_15M_US: i64 = GRID_15M_MS * US_PER_MS;
/// Earliest plausible timestamp, 2009-01-01T00:00:00Z, in milliseconds.
pub const MIN_PLAUSIBLE_MS: i64 = 1_230_768_000_000;
/// Exclusive upper bound, 2100-01-01T00:00:00Z, in milliseconds.
pub const MAX_PLAUSIBLE_MS: i64 = 4_102_444_800_000;
/// Earliest plausible timestamp in microseconds.
pub const MIN_PLAUSIBLE_US: i64 = MIN_PLAUSIBLE_MS * US_PER_MS;
/// Exclusive upper bound in microseconds.
pub const MAX_PLAUSIBLE_US: i64 = MAX_PLAUSIBLE_MS * US_PER_MS;

/// Unit a raw archive timestamp appears to be expressed in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TsUnit {
    /// Milliseconds since the Unix epoch (13 digits in this era).
    Millisecond,
    /// Microseconds since the Unix epoch (16 digits in this era).
    Microsecond,
    /// Outside both plausible windows; do not guess.
    Unknown,
}

/// Detects the unit of one raw timestamp by magnitude. The windows do
/// not overlap (ms ends ~4.1e12, us starts ~1.23e15), so in-window
/// values classify unambiguously; else [`TsUnit::Unknown`].
pub fn detect_unit(ts: i64) -> TsUnit {
    if (MIN_PLAUSIBLE_MS..MAX_PLAUSIBLE_MS).contains(&ts) {
        TsUnit::Millisecond
    } else if (MIN_PLAUSIBLE_US..MAX_PLAUSIBLE_US).contains(&ts) {
        TsUnit::Microsecond
    } else {
        TsUnit::Unknown
    }
}

/// Counts of each detected unit across a raw series.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct UnitCounts {
    /// Total values examined.
    pub total: usize,
    /// Values detected as milliseconds.
    pub millisecond: usize,
    /// Values detected as microseconds.
    pub microsecond: usize,
    /// Values outside both plausible windows.
    pub unknown: usize,
}

impl UnitCounts {
    /// The single unit if all values agree; else `None`.
    pub fn uniform_unit(&self) -> Option<TsUnit> {
        if self.total == 0 || self.unknown > 0 {
            None
        } else if self.millisecond == self.total {
            Some(TsUnit::Millisecond)
        } else if self.microsecond == self.total {
            Some(TsUnit::Microsecond)
        } else {
            None
        }
    }

    /// True when both units are present (unit change between files).
    pub fn is_mixed(&self) -> bool {
        self.millisecond > 0 && self.microsecond > 0
    }
}

/// Counts detected units across a raw timestamp series.
pub fn count_units(raw: &[i64]) -> UnitCounts {
    let mut counts = UnitCounts {
        total: raw.len(),
        ..UnitCounts::default()
    };
    for &ts in raw {
        match detect_unit(ts) {
            TsUnit::Millisecond => counts.millisecond += 1,
            TsUnit::Microsecond => counts.microsecond += 1,
            TsUnit::Unknown => counts.unknown += 1,
        }
    }
    counts
}

/// Converts milliseconds to microseconds, `None` on overflow.
pub fn ms_to_us(ts_ms: i64) -> Option<i64> {
    ts_ms.checked_mul(US_PER_MS)
}

/// Sub-millisecond remainder in `0..1000`; open times: always zero.
pub fn sub_ms_remainder_us(ts_us: i64) -> i64 {
    ts_us.rem_euclid(US_PER_MS)
}

/// Converts microseconds to milliseconds only when exact; `None` if a
/// sub-millisecond part would be lost. Kline open times must pass this.
pub fn us_to_ms_exact(ts_us: i64) -> Option<i64> {
    if sub_ms_remainder_us(ts_us) == 0 {
        Some(ts_us / US_PER_MS)
    } else {
        None
    }
}

/// Converts microseconds to milliseconds, flooring. Lossy when the
/// remainder is non-zero; prefer [`us_to_ms_exact`] for open times.
pub fn us_to_ms_floor(ts_us: i64) -> i64 {
    ts_us.div_euclid(US_PER_MS)
}

/// Normalises one raw timestamp to milliseconds via [`detect_unit`];
/// `None` for unknown units or sub-millisecond remainders.
pub fn normalize_to_ms(ts: i64) -> Option<i64> {
    match detect_unit(ts) {
        TsUnit::Millisecond => Some(ts),
        TsUnit::Microsecond => us_to_ms_exact(ts),
        TsUnit::Unknown => None,
    }
}

/// Why one value in a series could not be normalised.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NormalizeErrorKind {
    /// Magnitude outside both plausible windows.
    UnknownUnit,
    /// Microsecond value with a non-zero sub-millisecond remainder.
    SubMillisecondRemainder,
}

/// First value that blocked [`normalize_series`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NormalizeError {
    /// Index of the offending value in the input slice.
    pub index: usize,
    /// The raw value as read from the archive file.
    pub ts: i64,
    /// Why it could not be normalised.
    pub kind: NormalizeErrorKind,
}

/// Normalises a raw series to milliseconds, accepting mixed units.
/// Fails at the first unknown/sub-millisecond value; never guesses.
pub fn normalize_series(raw: &[i64]) -> Result<Vec<i64>, NormalizeError> {
    let mut out = Vec::with_capacity(raw.len());
    for (index, &ts) in raw.iter().enumerate() {
        let fail = |kind| NormalizeError { index, ts, kind };
        match detect_unit(ts) {
            TsUnit::Millisecond => out.push(ts),
            TsUnit::Microsecond => match us_to_ms_exact(ts) {
                Some(ms) => out.push(ms),
                None => return Err(fail(NormalizeErrorKind::SubMillisecondRemainder)),
            },
            TsUnit::Unknown => return Err(fail(NormalizeErrorKind::UnknownUnit)),
        }
    }
    Ok(out)
}

/// True when `ts_ms` sits exactly on a `grid_ms` boundary anchored at
/// the Unix epoch. A non-positive grid never aligns.
pub fn is_aligned_ms(ts_ms: i64, grid_ms: i64) -> bool {
    grid_ms > 0 && ts_ms.rem_euclid(grid_ms) == 0
}

/// True when a raw microsecond value sits exactly on the 15-minute
/// grid (900,000,000 us) with no sub-millisecond remainder.
pub fn is_aligned_15m_us(ts_us: i64) -> bool {
    ts_us.rem_euclid(GRID_15M_US) == 0
}

/// Alignment summary of a raw series after unit normalisation.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct AlignmentReport {
    /// Total values examined.
    pub total: usize,
    /// Values detected as milliseconds.
    pub millisecond: usize,
    /// Values detected as microseconds.
    pub microsecond: usize,
    /// Values outside both plausible windows.
    pub unknown: usize,
    /// Microsecond values with a sub-millisecond remainder.
    pub sub_ms: usize,
    /// Normalised values exactly on the grid.
    pub aligned: usize,
    /// Normalised values off the grid.
    pub misaligned: usize,
    /// Index of the first unknown, sub-millisecond, or misaligned value.
    pub first_problem_index: Option<usize>,
}

impl AlignmentReport {
    /// True when every value normalised onto the grid (empty: false).
    pub fn is_clean(&self) -> bool {
        self.total > 0
            && self.unknown == 0
            && self.sub_ms == 0
            && self.misaligned == 0
            && self.aligned == self.total
    }
}

/// Checks a raw series against a millisecond grid ([`GRID_15M_MS`]
/// for 15m bars), normalising per value; mixed input is counted.
pub fn check_alignment(raw: &[i64], grid_ms: i64) -> AlignmentReport {
    let mut report = AlignmentReport {
        total: raw.len(),
        ..AlignmentReport::default()
    };
    for (index, &ts) in raw.iter().enumerate() {
        let mut problem = false;
        match detect_unit(ts) {
            TsUnit::Millisecond => {
                report.millisecond += 1;
                if is_aligned_ms(ts, grid_ms) {
                    report.aligned += 1;
                } else {
                    report.misaligned += 1;
                    problem = true;
                }
            }
            TsUnit::Microsecond => {
                report.microsecond += 1;
                match us_to_ms_exact(ts) {
                    Some(ms) if is_aligned_ms(ms, grid_ms) => report.aligned += 1,
                    Some(_) => {
                        report.misaligned += 1;
                        problem = true;
                    }
                    None => {
                        report.sub_ms += 1;
                        problem = true;
                    }
                }
            }
            TsUnit::Unknown => {
                report.unknown += 1;
                problem = true;
            }
        }
        if problem && report.first_problem_index.is_none() {
            report.first_problem_index = Some(index);
        }
    }
    report
}

/// Consecutive-step summary for a normalised millisecond series.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct StepReport {
    /// Adjacent pairs examined.
    pub pairs: usize,
    /// Pairs whose delta equals the expected step.
    pub exact: usize,
    /// Pairs with a larger delta (missing bars).
    pub gaps: usize,
    /// Pairs with a smaller/non-positive delta (dupes/disorder/slip).
    pub short_or_reversed: usize,
    /// Index of the second element of the first bad pair, if any.
    pub first_bad_index: Option<usize>,
}

impl StepReport {
    /// True when at least one pair exists and every delta is exact.
    pub fn is_clean(&self) -> bool {
        self.pairs > 0 && self.exact == self.pairs
    }
}

/// Checks consecutive deltas against `step_ms`, after
/// [`normalize_series`]; a leftover us value shows as absurd delta.
pub fn check_uniform_step_ms(series_ms: &[i64], step_ms: i64) -> StepReport {
    let mut report = StepReport::default();
    for (index, pair) in series_ms.windows(2).enumerate() {
        report.pairs += 1;
        let delta = pair[1].saturating_sub(pair[0]);
        if delta == step_ms {
            report.exact += 1;
        } else {
            if delta > step_ms {
                report.gaps += 1;
            } else {
                report.short_or_reversed += 1;
            }
            if report.first_bad_index.is_none() {
                report.first_bad_index = Some(index + 1);
            }
        }
    }
    report
}

#[cfg(test)]
mod tests {
    use super::*;

    // 2025-12-01T00:00:00Z, first bar of the Step 5 recorded dataset.
    const FIRST_MS: i64 = 1_764_547_200_000;
    const FIRST_US: i64 = 1_764_547_200_000_000;

    #[test]
    fn detects_millisecond_and_microsecond() {
        assert_eq!(detect_unit(FIRST_MS), TsUnit::Millisecond);
        assert_eq!(detect_unit(FIRST_US), TsUnit::Microsecond);
        assert_eq!(detect_unit(MIN_PLAUSIBLE_MS), TsUnit::Millisecond);
        assert_eq!(detect_unit(MIN_PLAUSIBLE_US), TsUnit::Microsecond);
        assert_eq!(detect_unit(MAX_PLAUSIBLE_MS - 1), TsUnit::Millisecond);
        assert_eq!(detect_unit(MAX_PLAUSIBLE_US - 1), TsUnit::Microsecond);
    }

    #[test]
    fn rejects_seconds_nanoseconds_and_out_of_window() {
        assert_eq!(detect_unit(1_764_547_200), TsUnit::Unknown); // seconds
        assert_eq!(detect_unit(FIRST_US * 1_000), TsUnit::Unknown); // nanos
        assert_eq!(detect_unit(0), TsUnit::Unknown);
        assert_eq!(detect_unit(-FIRST_MS), TsUnit::Unknown);
        assert_eq!(detect_unit(MAX_PLAUSIBLE_MS), TsUnit::Unknown);
        assert_eq!(detect_unit(MIN_PLAUSIBLE_MS - 1), TsUnit::Unknown);
        assert_eq!(detect_unit(100_000_000_000_000), TsUnit::Unknown); // gap
    }

    #[test]
    fn converts_exactly_and_refuses_remainder() {
        assert_eq!(ms_to_us(FIRST_MS), Some(FIRST_US));
        assert_eq!(ms_to_us(i64::MAX), None);
        assert_eq!(us_to_ms_exact(FIRST_US), Some(FIRST_MS));
        assert_eq!(us_to_ms_exact(FIRST_US + 500), None);
        assert_eq!(sub_ms_remainder_us(FIRST_US + 500), 500);
        assert_eq!(us_to_ms_floor(FIRST_US + 999), FIRST_MS);
        assert_eq!(us_to_ms_floor(-1_500), -2);
        assert_eq!(sub_ms_remainder_us(-1_500), 500);
        assert_eq!(normalize_to_ms(FIRST_MS), Some(FIRST_MS));
        assert_eq!(normalize_to_ms(FIRST_US), Some(FIRST_MS));
        assert_eq!(normalize_to_ms(FIRST_US + 1), None);
        assert_eq!(normalize_to_ms(1_764_547_200), None);
    }

    #[test]
    fn counts_and_uniformity() {
        let counts = count_units(&[FIRST_MS, FIRST_MS + GRID_15M_MS]);
        assert_eq!(counts.uniform_unit(), Some(TsUnit::Millisecond));
        assert!(!counts.is_mixed());
        let counts = count_units(&[FIRST_MS, FIRST_US + GRID_15M_US, 42]);
        assert_eq!(counts.total, 3);
        assert_eq!(counts.millisecond, 1);
        assert_eq!(counts.microsecond, 1);
        assert_eq!(counts.unknown, 1);
        assert!(counts.is_mixed());
        assert_eq!(counts.uniform_unit(), None);
        assert_eq!(count_units(&[]).uniform_unit(), None);
    }

    #[test]
    fn normalizes_mixed_series_across_unit_change() {
        let raw = [
            FIRST_MS,
            FIRST_MS + GRID_15M_MS,
            FIRST_US + 2 * GRID_15M_US,
            FIRST_US + 3 * GRID_15M_US,
        ];
        let normalized = normalize_series(&raw).expect("mixed units normalise");
        let expected: Vec<i64> = (0..4).map(|i| FIRST_MS + i * GRID_15M_MS).collect();
        assert_eq!(normalized, expected);
        assert!(check_uniform_step_ms(&normalized, GRID_15M_MS).is_clean());
    }

    #[test]
    fn normalize_series_reports_first_bad_value() {
        let err = normalize_series(&[FIRST_MS, FIRST_US + 250, 42]).expect_err("sub-ms must fail");
        assert_eq!(err.index, 1);
        assert_eq!(err.ts, FIRST_US + 250);
        assert_eq!(err.kind, NormalizeErrorKind::SubMillisecondRemainder);
        let err = normalize_series(&[FIRST_US, 1_764_547_200]).expect_err("seconds must fail");
        assert_eq!(err.index, 1);
        assert_eq!(err.kind, NormalizeErrorKind::UnknownUnit);
    }

    #[test]
    fn alignment_clean_for_mixed_on_grid_series() {
        let raw = [FIRST_MS, FIRST_US + GRID_15M_US, FIRST_MS + 2 * GRID_15M_MS];
        let report = check_alignment(&raw, GRID_15M_MS);
        assert!(report.is_clean());
        assert_eq!(report.aligned, 3);
        assert_eq!(report.millisecond, 2);
        assert_eq!(report.microsecond, 1);
        assert_eq!(report.first_problem_index, None);
        assert!(is_aligned_15m_us(FIRST_US));
        assert!(!is_aligned_15m_us(FIRST_US + 1_000));
        assert!(!check_alignment(&[], GRID_15M_MS).is_clean());
    }

    #[test]
    fn alignment_flags_misaligned_sub_ms_and_unknown() {
        let raw = [
            FIRST_MS,
            FIRST_MS + 60_000, // one minute off the 15m grid
            FIRST_US + 500,    // sub-millisecond remainder
            1_764_547_200,     // seconds: unknown unit
            FIRST_US + GRID_15M_US,
        ];
        let report = check_alignment(&raw, GRID_15M_MS);
        assert!(!report.is_clean());
        assert_eq!(report.aligned, 2);
        assert_eq!(report.misaligned, 1);
        assert_eq!(report.sub_ms, 1);
        assert_eq!(report.unknown, 1);
        assert_eq!(report.first_problem_index, Some(1));
        assert!(!is_aligned_ms(FIRST_MS, 0));
        assert!(!is_aligned_ms(FIRST_MS, -GRID_15M_MS));
    }

    #[test]
    fn step_check_catches_gap_duplicate_and_unit_slip() {
        let gapped = [FIRST_MS, FIRST_MS + GRID_15M_MS, FIRST_MS + 3 * GRID_15M_MS];
        let report = check_uniform_step_ms(&gapped, GRID_15M_MS);
        assert!(!report.is_clean());
        assert_eq!(report.gaps, 1);
        assert_eq!(report.first_bad_index, Some(2));
        let report = check_uniform_step_ms(&[FIRST_MS, FIRST_MS], GRID_15M_MS);
        assert_eq!(report.short_or_reversed, 1);
        // A microsecond value that was never normalised.
        let slipped = [FIRST_MS, FIRST_US + GRID_15M_US];
        assert_eq!(check_uniform_step_ms(&slipped, GRID_15M_MS).gaps, 1);
        assert!(!check_uniform_step_ms(&[FIRST_MS], GRID_15M_MS).is_clean());
    }
}
