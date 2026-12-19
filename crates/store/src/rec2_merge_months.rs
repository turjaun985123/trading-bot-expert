//! Merge monthly recorded-candle sets into one ordered series.
//!
//! Step 5 extends the recorded BTCUSDT 15m dataset to twelve monthly sets
//! (2025-12 through 2026-11), parsed separately, so they can arrive in any
//! order, overlap at boundaries, or repeat a candle. This module sorts by
//! `open_time_ms`, resolves duplicates under an explicit policy, and checks
//! continuity at the expected interval. Pure computation: no I/O; continuity
//! says nothing about price correctness or performance.

use std::fmt;

/// Milliseconds in one 15-minute interval.
pub const INTERVAL_15M_MS: i64 = 900_000;

/// One recorded candle row.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Candle {
    pub open_time_ms: i64,
    pub open: f64,
    pub high: f64,
    pub low: f64,
    pub close: f64,
    pub volume: f64,
}

impl Candle {
    /// Whether every price/volume field is bit-identical to `other`
    /// (same-payload NaNs count as equal; `open_time_ms` is not compared).
    pub fn same_values(&self, other: &Self) -> bool {
        self.open.to_bits() == other.open.to_bits()
            && self.high.to_bits() == other.high.to_bits()
            && self.low.to_bits() == other.low.to_bits()
            && self.close.to_bits() == other.close.to_bits()
            && self.volume.to_bits() == other.volume.to_bits()
    }
}

/// Candles parsed from one monthly set, labelled for diagnostics.
#[derive(Debug, Clone, PartialEq)]
pub struct MonthlyCandleSet {
    pub label: String,
    pub candles: Vec<Candle>,
}

impl MonthlyCandleSet {
    /// Create a labelled monthly set.
    pub fn new(label: impl Into<String>, candles: Vec<Candle>) -> Self {
        Self {
            label: label.into(),
            candles,
        }
    }
}

/// How [`merge_monthly_sets`] resolves candles sharing an `open_time_ms`.
/// "First"/"last" mean input order: set order, then order within a set.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DuplicatePolicy {
    KeepFirst,
    KeepLast,
    Reject,
}

/// One dropped duplicate candle.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DuplicateRecord {
    pub open_time_ms: i64,
    pub kept_label: String,
    pub dropped_label: String,
    /// Whether dropped values differed from kept ones; if so the sets
    /// disagree and the kept values are a policy choice, not a fact.
    pub conflicting: bool,
}

/// A run of missing intervals between two candles.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Gap {
    pub after_open_time_ms: i64,
    pub before_open_time_ms: i64,
    /// Whole intervals missing between the two candles.
    pub missing_count: u64,
}

/// Continuity findings at a fixed interval.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContinuityReport {
    pub interval_ms: i64,
    pub candle_count: usize,
    pub first_open_time_ms: Option<i64>,
    pub last_open_time_ms: Option<i64>,
    /// Count a gap-free series spanning first..=last would hold.
    pub expected_count: u64,
    pub gaps: Vec<Gap>,
    /// Open times not aligned to the interval grid (`t % interval != 0`).
    pub misaligned_open_times_ms: Vec<i64>,
    /// Adjacent pairs that did not increase (duplicates or out of order).
    pub non_increasing_pairs: usize,
}

impl ContinuityReport {
    /// Total missing intervals across all gaps.
    pub fn total_missing(&self) -> u64 {
        self.gaps.iter().map(|gap| gap.missing_count).sum()
    }

    /// Non-empty, aligned, gap-free run of consecutive intervals.
    pub fn is_continuous(&self) -> bool {
        self.candle_count > 0
            && self.gaps.is_empty()
            && self.misaligned_open_times_ms.is_empty()
            && self.non_increasing_pairs == 0
            && self.expected_count == self.candle_count as u64
    }
}

/// Result of a successful merge.
#[derive(Debug, Clone, PartialEq)]
pub struct MergeOutcome {
    pub candles: Vec<Candle>,
    pub input_count: usize,
    pub duplicates: Vec<DuplicateRecord>,
    pub continuity: ContinuityReport,
}

impl MergeOutcome {
    /// Number of duplicate candles dropped.
    pub fn duplicates_removed(&self) -> usize {
        self.duplicates.len()
    }

    /// Dropped duplicates whose values disagreed with the kept candle.
    pub fn conflicting_duplicates(&self) -> usize {
        self.duplicates
            .iter()
            .filter(|duplicate| duplicate.conflicting)
            .count()
    }
}

/// Why a merge or continuity check could not run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MergeError {
    InvalidInterval { interval_ms: i64 },
    Duplicate {
        open_time_ms: i64,
        first_label: String,
        duplicate_label: String,
        conflicting: bool,
    },
}

impl fmt::Display for MergeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidInterval { interval_ms } => {
                write!(f, "interval must be positive, got {interval_ms} ms")
            }
            Self::Duplicate {
                open_time_ms,
                first_label,
                duplicate_label,
                conflicting,
            } => write!(
                f,
                "duplicate candle at {open_time_ms} ms in {duplicate_label} \
                 (first seen in {first_label}, conflicting values: {conflicting})"
            ),
        }
    }
}

impl std::error::Error for MergeError {}

/// Check continuity of `candles` at `interval_ms`, examined as given:
/// out-of-order/duplicated times are reported, not sorted away.
pub fn check_continuity(
    candles: &[Candle],
    interval_ms: i64,
) -> Result<ContinuityReport, MergeError> {
    if interval_ms <= 0 {
        return Err(MergeError::InvalidInterval { interval_ms });
    }
    let mut gaps = Vec::new();
    let mut misaligned = Vec::new();
    let mut non_increasing_pairs = 0_usize;
    for candle in candles {
        if candle.open_time_ms.rem_euclid(interval_ms) != 0 {
            misaligned.push(candle.open_time_ms);
        }
    }
    for pair in candles.windows(2) {
        let step = pair[1].open_time_ms.saturating_sub(pair[0].open_time_ms);
        if step <= 0 {
            non_increasing_pairs += 1;
        } else if step > interval_ms {
            gaps.push(Gap {
                after_open_time_ms: pair[0].open_time_ms,
                before_open_time_ms: pair[1].open_time_ms,
                missing_count: u64::try_from((step - 1) / interval_ms).unwrap_or(0),
            });
        }
    }
    let first = candles.first().map(|candle| candle.open_time_ms);
    let last = candles.last().map(|candle| candle.open_time_ms);
    let expected_count = match (first, last) {
        (Some(first), Some(last)) if last >= first => {
            u64::try_from((last - first) / interval_ms + 1).unwrap_or(0)
        }
        _ => 0,
    };
    Ok(ContinuityReport {
        interval_ms,
        candle_count: candles.len(),
        first_open_time_ms: first,
        last_open_time_ms: last,
        expected_count,
        gaps,
        misaligned_open_times_ms: misaligned,
        non_increasing_pairs,
    })
}

/// Merge monthly sets into one sorted, deduplicated series and check its
/// continuity at `interval_ms`. Sets and candles may be unsorted; ties keep
/// input order. Gaps do not fail the merge; they are reported to judge.
pub fn merge_monthly_sets(
    sets: Vec<MonthlyCandleSet>,
    interval_ms: i64,
    policy: DuplicatePolicy,
) -> Result<MergeOutcome, MergeError> {
    if interval_ms <= 0 {
        return Err(MergeError::InvalidInterval { interval_ms });
    }
    // Tag each candle with its set label and global input position.
    let mut tagged: Vec<(i64, usize, String, Candle)> = Vec::new();
    for set in sets {
        for candle in set.candles {
            let position = tagged.len();
            tagged.push((candle.open_time_ms, position, set.label.clone(), candle));
        }
    }
    let input_count = tagged.len();
    tagged.sort_by_key(|entry| (entry.0, entry.1));

    let mut candles: Vec<Candle> = Vec::with_capacity(input_count);
    let mut duplicates: Vec<DuplicateRecord> = Vec::new();
    let mut index = 0;
    while index < tagged.len() {
        // One group of equal open_time_ms, in input order.
        let mut end = index + 1;
        while end < tagged.len() && tagged[end].0 == tagged[index].0 {
            end += 1;
        }
        let group = &tagged[index..end];
        if group.len() > 1 && policy == DuplicatePolicy::Reject {
            return Err(MergeError::Duplicate {
                open_time_ms: group[0].0,
                first_label: group[0].2.clone(),
                duplicate_label: group[1].2.clone(),
                conflicting: !group[0].3.same_values(&group[1].3),
            });
        }
        let kept = match policy {
            DuplicatePolicy::KeepLast => &group[group.len() - 1],
            DuplicatePolicy::KeepFirst | DuplicatePolicy::Reject => &group[0],
        };
        for entry in group {
            if entry.1 != kept.1 {
                duplicates.push(DuplicateRecord {
                    open_time_ms: entry.0,
                    kept_label: kept.2.clone(),
                    dropped_label: entry.2.clone(),
                    conflicting: !kept.3.same_values(&entry.3),
                });
            }
        }
        candles.push(kept.3);
        index = end;
    }

    let continuity = check_continuity(&candles, interval_ms)?;
    Ok(MergeOutcome {
        candles,
        input_count,
        duplicates,
        continuity,
    })
}

/// Merge monthly 15m sets; see [`merge_monthly_sets`].
pub fn merge_monthly_15m(
    sets: Vec<MonthlyCandleSet>,
    policy: DuplicatePolicy,
) -> Result<MergeOutcome, MergeError> {
    merge_monthly_sets(sets, INTERVAL_15M_MS, policy)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn candle(open_time_ms: i64, close: f64) -> Candle {
        Candle {
            open_time_ms,
            open: close,
            high: close,
            low: close,
            close,
            volume: 1.0,
        }
    }

    fn at(step: i64, close: f64) -> Candle {
        candle(step * INTERVAL_15M_MS, close)
    }

    fn open_times(outcome: &MergeOutcome) -> Vec<i64> {
        outcome
            .candles
            .iter()
            .map(|candle| candle.open_time_ms)
            .collect()
    }

    #[test]
    fn merges_unsorted_months_into_sorted_continuous_series() {
        let january = MonthlyCandleSet::new("2026-01", vec![at(5, 6.0), at(4, 5.0)]);
        let december = MonthlyCandleSet::new("2025-12", vec![at(2, 3.0), at(0, 1.0), at(1, 2.0)]);
        let boundary = MonthlyCandleSet::new("extra", vec![at(3, 4.0)]);
        let outcome =
            merge_monthly_15m(vec![january, december, boundary], DuplicatePolicy::Reject)
                .unwrap();
        assert_eq!(outcome.input_count, 6);
        assert_eq!(outcome.duplicates_removed(), 0);
        assert_eq!(
            open_times(&outcome),
            vec![0, 900_000, 1_800_000, 2_700_000, 3_600_000, 4_500_000]
        );
        assert!(outcome.continuity.is_continuous());
        assert_eq!(outcome.continuity.expected_count, 6);
        assert_eq!(outcome.continuity.first_open_time_ms, Some(0));
        assert_eq!(outcome.continuity.last_open_time_ms, Some(4_500_000));
    }

    #[test]
    fn keep_first_drops_later_duplicate_and_flags_conflict() {
        let december = MonthlyCandleSet::new("2025-12", vec![at(0, 1.0), at(1, 2.0)]);
        let january = MonthlyCandleSet::new("2026-01", vec![at(1, 99.0), at(2, 3.0)]);
        let outcome =
            merge_monthly_15m(vec![december, january], DuplicatePolicy::KeepFirst).unwrap();
        assert_eq!(open_times(&outcome), vec![0, 900_000, 1_800_000]);
        assert!((outcome.candles[1].close - 2.0).abs() < f64::EPSILON);
        assert_eq!(outcome.duplicates_removed(), 1);
        assert_eq!(outcome.conflicting_duplicates(), 1);
        assert_eq!(outcome.duplicates[0].kept_label, "2025-12");
        assert_eq!(outcome.duplicates[0].dropped_label, "2026-01");
        assert!(outcome.continuity.is_continuous());
    }

    #[test]
    fn keep_last_keeps_latest_and_identical_duplicate_is_not_conflicting() {
        let first = MonthlyCandleSet::new("a", vec![at(0, 1.0), at(1, 2.0)]);
        let second = MonthlyCandleSet::new("b", vec![at(0, 1.0), at(1, 7.0)]);
        let outcome = merge_monthly_15m(vec![first, second], DuplicatePolicy::KeepLast).unwrap();
        assert!((outcome.candles[1].close - 7.0).abs() < f64::EPSILON);
        assert_eq!(outcome.duplicates_removed(), 2);
        // The at(0) copy was identical; only at(1) disagreed.
        assert_eq!(outcome.conflicting_duplicates(), 1);
        assert_eq!(outcome.duplicates[0].kept_label, "b");
        assert_eq!(outcome.duplicates[0].dropped_label, "a");
        assert!(!outcome.duplicates[0].conflicting);
    }

    #[test]
    fn reject_fails_on_smallest_duplicate_time() {
        let first = MonthlyCandleSet::new("a", vec![at(2, 3.0), at(0, 1.0)]);
        let second = MonthlyCandleSet::new("b", vec![at(2, 3.0), at(0, 9.0)]);
        let error = merge_monthly_15m(vec![first, second], DuplicatePolicy::Reject).unwrap_err();
        assert_eq!(
            error,
            MergeError::Duplicate {
                open_time_ms: 0,
                first_label: "a".to_string(),
                duplicate_label: "b".to_string(),
                conflicting: true,
            }
        );
        assert!(error.to_string().contains("duplicate candle at 0 ms"));
    }

    #[test]
    fn gap_between_months_is_reported_not_hidden() {
        let december = MonthlyCandleSet::new("2025-12", vec![at(0, 1.0), at(1, 2.0)]);
        // Steps 2 and 3 missing: a two-candle hole at the boundary.
        let january = MonthlyCandleSet::new("2026-01", vec![at(4, 5.0), at(5, 6.0)]);
        let outcome =
            merge_monthly_15m(vec![december, january], DuplicatePolicy::KeepFirst).unwrap();
        assert!(!outcome.continuity.is_continuous());
        assert_eq!(outcome.continuity.expected_count, 6);
        assert_eq!(outcome.continuity.candle_count, 4);
        assert_eq!(outcome.continuity.total_missing(), 2);
        assert_eq!(
            outcome.continuity.gaps,
            vec![Gap {
                after_open_time_ms: 900_000,
                before_open_time_ms: 3_600_000,
                missing_count: 2,
            }]
        );
    }

    #[test]
    fn continuity_flags_misaligned_and_non_increasing_input() {
        let candles = vec![at(1, 2.0), candle(900_001, 3.0), at(1, 2.0), at(0, 1.0)];
        let report = check_continuity(&candles, INTERVAL_15M_MS).unwrap();
        assert_eq!(report.misaligned_open_times_ms, vec![900_001]);
        assert_eq!(report.non_increasing_pairs, 2);
        assert!(!report.is_continuous());
    }

    #[test]
    fn empty_merge_and_single_candle() {
        let empty = merge_monthly_15m(
            vec![MonthlyCandleSet::new("2025-12", Vec::new())],
            DuplicatePolicy::KeepFirst,
        )
        .unwrap();
        assert!(empty.candles.is_empty());
        assert_eq!(empty.input_count, 0);
        assert_eq!(empty.continuity.first_open_time_ms, None);
        assert!(!empty.continuity.is_continuous());

        let single = check_continuity(&[at(3, 4.0)], INTERVAL_15M_MS).unwrap();
        assert!(single.is_continuous());
        assert_eq!(single.expected_count, 1);
    }

    #[test]
    fn invalid_interval_is_rejected_everywhere() {
        for interval_ms in [0, -900_000] {
            assert_eq!(
                check_continuity(&[], interval_ms),
                Err(MergeError::InvalidInterval { interval_ms })
            );
            assert_eq!(
                merge_monthly_sets(Vec::new(), interval_ms, DuplicatePolicy::KeepFirst),
                Err(MergeError::InvalidInterval { interval_ms })
            );
        }
    }
}
