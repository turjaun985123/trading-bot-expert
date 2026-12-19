//! Range slicing by timestamp with walk-forward fold-window extraction.
//!
//! Recorded candles (for example BTCUSDT 15-minute bars) are held sorted
//! ascending by open time. Walk-forward evaluation needs, per fold, a
//! train window followed immediately by a test window: parameters are
//! selected on train only, then scored on the following test bars.
//!
//! Windows are half-open `[start_ms, end_ms)`: the bar opening exactly
//! at `end_ms` belongs to the next window, never both. That keeps a test
//! fold from leaking into the preceding train fold, and adjacent test
//! folds (step equal to test length) partition the out-of-sample period
//! with no overlap and no gap.
//!
//! Only complete folds are produced: a fold is emitted only when its
//! whole test window lies within recorded coverage (last bar open plus
//! one bar interval), so a truncated tail is dropped rather than scored
//! on fewer bars. Gaps inside a window do not drop the fold;
//! [`FoldWindow::is_complete`] reports whether the expected bar counts
//! are present, so callers can refuse a fold with missing data.
//! This module only selects rows; it claims nothing about performance.

use std::fmt;
use std::ops::Range;

/// Milliseconds in one day.
pub const DAY_MS: i64 = 86_400_000;
/// Milliseconds in one 15-minute bar.
pub const FIFTEEN_MIN_MS: i64 = 900_000;

/// One recorded bar, reduced to the fields slicing needs.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FoldBar {
    /// Bar open time, milliseconds since the Unix epoch.
    pub open_time_ms: i64,
    /// Open price.
    pub open: f64,
    /// Close price.
    pub close: f64,
    /// Traded volume in base-asset units.
    pub volume: f64,
}

/// Walk-forward fold geometry, all durations in milliseconds.
///
/// Durations must be positive whole multiples of `bar_ms` so fold
/// boundaries land on bar open times. [`FoldSpec::walk_forward_15m`]
/// is train 30d / test 7d / step 7d, yielding 47 folds over 365 days.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct FoldSpec {
    /// Train window length; parameters are selected on these bars only.
    pub train_ms: i64,
    /// Test window length, starting where the train window ends.
    pub test_ms: i64,
    /// Advance between successive fold starts.
    pub step_ms: i64,
    /// Bar interval of the recorded data.
    pub bar_ms: i64,
}

impl FoldSpec {
    /// Creates a spec, rejecting non-positive or non-multiple durations.
    pub fn new(train_ms: i64, test_ms: i64, step_ms: i64, bar_ms: i64) -> Result<Self, SliceError> {
        let spec = Self {
            train_ms,
            test_ms,
            step_ms,
            bar_ms,
        };
        spec.validate()?;
        Ok(spec)
    }

    /// Step 5 geometry: 30-day train, 7-day test, 7-day step, 15m bars.
    pub fn walk_forward_15m() -> Self {
        Self {
            train_ms: 30 * DAY_MS,
            test_ms: 7 * DAY_MS,
            step_ms: 7 * DAY_MS,
            bar_ms: FIFTEEN_MIN_MS,
        }
    }

    /// Checks every duration is positive and a whole multiple of the bar.
    pub fn validate(&self) -> Result<(), SliceError> {
        if self.bar_ms <= 0 {
            return Err(SliceError::NonPositive {
                field: "bar_ms",
                value: self.bar_ms,
            });
        }
        for (field, value) in [
            ("train_ms", self.train_ms),
            ("test_ms", self.test_ms),
            ("step_ms", self.step_ms),
        ] {
            if value <= 0 {
                return Err(SliceError::NonPositive { field, value });
            }
            if (value / self.bar_ms) * self.bar_ms != value {
                return Err(SliceError::NotBarMultiple {
                    field,
                    value,
                    bar_ms: self.bar_ms,
                });
            }
        }
        Ok(())
    }

    /// Expected train bar count for a gap-free recording.
    pub fn expected_train_bars(&self) -> usize {
        expected_bars(self.train_ms, self.bar_ms).unwrap_or(0)
    }

    /// Expected test bar count for a gap-free recording.
    pub fn expected_test_bars(&self) -> usize {
        expected_bars(self.test_ms, self.bar_ms).unwrap_or(0)
    }
}

/// One extracted fold: index ranges plus the window bounds they came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FoldWindow {
    /// Zero-based fold number, in chronological order.
    pub index: usize,
    /// Inclusive train start, epoch milliseconds.
    pub train_start_ms: i64,
    /// Train end and test start (the boundary bar is test, not train).
    pub test_start_ms: i64,
    /// Exclusive test end, epoch milliseconds.
    pub test_end_ms: i64,
    /// Indices of train bars within the source slice.
    pub train: Range<usize>,
    /// Indices of test bars within the source slice.
    pub test: Range<usize>,
}

impl FoldWindow {
    /// Borrowed train bars from the slice this window was extracted from.
    pub fn train_slice<'a>(&self, rows: &'a [FoldBar]) -> &'a [FoldBar] {
        &rows[self.train.clone()]
    }

    /// Borrowed test bars from the slice this window was extracted from.
    pub fn test_slice<'a>(&self, rows: &'a [FoldBar]) -> &'a [FoldBar] {
        &rows[self.test.clone()]
    }

    /// Train bars actually present (below expected when data has gaps).
    pub fn train_len(&self) -> usize {
        self.train.end - self.train.start
    }

    /// Test bars actually present (below expected when data has gaps).
    pub fn test_len(&self) -> usize {
        self.test.end - self.test.start
    }

    /// `true` when both windows hold their full expected bar counts.
    pub fn is_complete(&self, spec: &FoldSpec) -> bool {
        self.train_len() == spec.expected_train_bars()
            && self.test_len() == spec.expected_test_bars()
    }
}

/// Errors from range slicing and fold extraction.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SliceError {
    /// A range start is after its end.
    StartAfterEnd { start_ms: i64, end_ms: i64 },
    /// A spec duration is zero or negative.
    NonPositive { field: &'static str, value: i64 },
    /// A spec duration is not a whole multiple of the bar interval.
    NotBarMultiple {
        field: &'static str,
        value: i64,
        bar_ms: i64,
    },
    /// Bars are not strictly increasing by open time at this position.
    NotStrictlyIncreasing {
        index: usize,
        previous_ms: i64,
        found_ms: i64,
    },
}

impl fmt::Display for SliceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::StartAfterEnd { start_ms, end_ms } => {
                write!(f, "range start {start_ms} is after end {end_ms}")
            }
            Self::NonPositive { field, value } => {
                write!(f, "{field} must be positive, got {value}")
            }
            Self::NotBarMultiple {
                field,
                value,
                bar_ms,
            } => {
                write!(f, "{field} {value} is not a multiple of bar {bar_ms}")
            }
            Self::NotStrictlyIncreasing {
                index,
                previous_ms,
                found_ms,
            } => write!(
                f,
                "bar {index} open {found_ms} is not after previous {previous_ms}"
            ),
        }
    }
}

impl std::error::Error for SliceError {}

/// Bar count for `duration_ms` at `bar_ms`, or `None` if not exact.
pub fn expected_bars(duration_ms: i64, bar_ms: i64) -> Option<usize> {
    if duration_ms <= 0 || bar_ms <= 0 || (duration_ms / bar_ms) * bar_ms != duration_ms {
        return None;
    }
    usize::try_from(duration_ms / bar_ms).ok()
}

/// First index whose open time is at or after `time_ms` (binary search).
///
/// Assumes `rows` is sorted ascending by open time.
pub fn lower_bound(rows: &[FoldBar], time_ms: i64) -> usize {
    rows.partition_point(|row| row.open_time_ms < time_ms)
}

/// Index range of bars in `[start_ms, end_ms)`; bounds between bar open
/// times snap inward. Assumes `rows` sorted ascending by open time.
pub fn range_indices(
    rows: &[FoldBar],
    start_ms: i64,
    end_ms: i64,
) -> Result<Range<usize>, SliceError> {
    if start_ms > end_ms {
        return Err(SliceError::StartAfterEnd { start_ms, end_ms });
    }
    let start = lower_bound(rows, start_ms);
    Ok(start..lower_bound(rows, end_ms).max(start))
}

/// Borrowed bars in `[start_ms, end_ms)`; see [`range_indices`].
pub fn slice_range(rows: &[FoldBar], start_ms: i64, end_ms: i64) -> Result<&[FoldBar], SliceError> {
    Ok(&rows[range_indices(rows, start_ms, end_ms)?])
}

/// Index ranges for a window plus up to `warmup_bars` bars before it.
///
/// Returns `(warmup, main)`. Warmup clamps at the data start, so it may
/// hold fewer bars than requested; callers needing indicator history
/// must check its length. Warmup never overlaps the window itself.
pub fn range_with_warmup(
    rows: &[FoldBar],
    start_ms: i64,
    end_ms: i64,
    warmup_bars: usize,
) -> Result<(Range<usize>, Range<usize>), SliceError> {
    let main = range_indices(rows, start_ms, end_ms)?;
    Ok((main.start.saturating_sub(warmup_bars)..main.start, main))
}

/// Exclusive end of recorded coverage: last open time plus one bar.
///
/// `None` for empty input. A fold whose test end exceeds this would be
/// scored on a truncated window and is therefore not emitted.
pub fn coverage_end_ms(rows: &[FoldBar], bar_ms: i64) -> Option<i64> {
    rows.last()
        .map(|last| last.open_time_ms.saturating_add(bar_ms))
}

/// Rejects duplicate or out-of-order open times, which would otherwise
/// let one timestamp be counted twice inside a window.
pub fn validate_strictly_increasing(rows: &[FoldBar]) -> Result<(), SliceError> {
    for (index, pair) in rows.windows(2).enumerate() {
        if pair[1].open_time_ms <= pair[0].open_time_ms {
            return Err(SliceError::NotStrictlyIncreasing {
                index: index + 1,
                previous_ms: pair[0].open_time_ms,
                found_ms: pair[1].open_time_ms,
            });
        }
    }
    Ok(())
}

/// All complete walk-forward folds over `rows`, anchored at the first bar.
///
/// Fold `k` trains on `[anchor + k*step, anchor + k*step + train)` and
/// tests on the following `[train_end, train_end + test)`. Folds are
/// emitted while the full test window fits inside recorded coverage;
/// empty input yields no folds, not an error.
pub fn extract_folds(rows: &[FoldBar], spec: &FoldSpec) -> Result<Vec<FoldWindow>, SliceError> {
    spec.validate()?;
    validate_strictly_increasing(rows)?;
    if rows.is_empty() {
        return Ok(Vec::new());
    }
    let anchor_ms = rows[0].open_time_ms;
    let coverage_end = coverage_end_ms(rows, spec.bar_ms).unwrap_or(anchor_ms);
    let mut folds = Vec::new();
    let mut index = 0usize;
    loop {
        let offset = i64::try_from(index)
            .ok()
            .and_then(|k| k.checked_mul(spec.step_ms));
        let Some(train_start_ms) = offset.and_then(|o| anchor_ms.checked_add(o)) else {
            break;
        };
        let Some(test_start_ms) = train_start_ms.checked_add(spec.train_ms) else {
            break;
        };
        let Some(test_end_ms) = test_start_ms.checked_add(spec.test_ms) else {
            break;
        };
        if test_end_ms > coverage_end {
            break;
        }
        folds.push(FoldWindow {
            index,
            train_start_ms,
            test_start_ms,
            test_end_ms,
            train: range_indices(rows, train_start_ms, test_start_ms)?,
            test: range_indices(rows, test_start_ms, test_end_ms)?,
        });
        index += 1;
    }
    Ok(folds)
}

/// The fold at `index`, or `None` when the recording has fewer folds.
pub fn extract_fold_at(
    rows: &[FoldBar],
    spec: &FoldSpec,
    index: usize,
) -> Result<Option<FoldWindow>, SliceError> {
    Ok(extract_folds(rows, spec)?.into_iter().nth(index))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bar(open_time_ms: i64) -> FoldBar {
        FoldBar {
            open_time_ms,
            open: 100.0,
            close: 100.5,
            volume: 1.25,
        }
    }

    fn daily_bars(days: i64) -> Vec<FoldBar> {
        (0..days).map(|day| bar(day * DAY_MS)).collect()
    }

    fn daily_spec() -> FoldSpec {
        FoldSpec::new(30 * DAY_MS, 7 * DAY_MS, 7 * DAY_MS, DAY_MS).expect("valid spec")
    }

    #[test]
    fn slice_range_is_half_open_and_snaps_inward() {
        let rows = daily_bars(5);
        let slice = slice_range(&rows, DAY_MS, 3 * DAY_MS).expect("valid range");
        assert_eq!(slice.len(), 2);
        assert_eq!(slice[0].open_time_ms, DAY_MS);
        assert_eq!(slice[1].open_time_ms, 2 * DAY_MS);
        let snapped = slice_range(&rows, 1, 2 * DAY_MS).expect("valid range");
        assert_eq!(snapped.len(), 1);
        assert!((snapped[0].close - 100.5).abs() < f64::EPSILON);
    }

    #[test]
    fn inverted_range_and_bad_spec_are_rejected() {
        let rows = daily_bars(3);
        let err = slice_range(&rows, 2 * DAY_MS, DAY_MS).expect_err("inverted");
        assert_eq!(
            err,
            SliceError::StartAfterEnd {
                start_ms: 2 * DAY_MS,
                end_ms: DAY_MS
            }
        );
        assert!(matches!(
            FoldSpec::new(0, DAY_MS, DAY_MS, DAY_MS),
            Err(SliceError::NonPositive {
                field: "train_ms",
                ..
            })
        ));
        assert!(matches!(
            FoldSpec::new(DAY_MS + 1, DAY_MS, DAY_MS, DAY_MS),
            Err(SliceError::NotBarMultiple {
                field: "train_ms",
                ..
            })
        ));
        assert_eq!(expected_bars(7 * DAY_MS, FIFTEEN_MIN_MS), Some(672));
        assert_eq!(expected_bars(DAY_MS + 1, DAY_MS), None);
    }

    #[test]
    fn year_of_data_yields_47_complete_folds() {
        // 365 daily bars stand in for 35,040 15-minute bars: same
        // 30d/7d/7d geometry, so the fold count must match Step 5.
        let rows = daily_bars(365);
        let spec = daily_spec();
        let folds = extract_folds(&rows, &spec).expect("extract folds");
        assert_eq!(folds.len(), 47);
        assert!(folds.iter().all(|fold| fold.is_complete(&spec)));
        assert_eq!(folds[0].train, 0..30);
        assert_eq!(folds[0].test, 30..37);
        assert_eq!(folds[46].test_end_ms, 359 * DAY_MS);
        assert_eq!(folds[46].test_slice(&rows).len(), 7);
        assert_eq!(folds[46].train_slice(&rows).len(), 30);
    }

    #[test]
    fn train_and_test_never_overlap_and_tests_partition() {
        let rows = daily_bars(120);
        let spec = daily_spec();
        let folds = extract_folds(&rows, &spec).expect("extract folds");
        for fold in &folds {
            assert_eq!(fold.train.end, fold.test.start);
            assert_eq!(fold.test_start_ms, fold.train_start_ms + spec.train_ms);
        }
        for pair in folds.windows(2) {
            assert_eq!(pair[0].test.end, pair[1].test.start);
            assert_eq!(pair[0].test_end_ms, pair[1].test_start_ms);
        }
    }

    #[test]
    fn truncated_tail_fold_is_dropped() {
        // 40 days fits one 37-day fold; the next would end at day 44.
        let folds = extract_folds(&daily_bars(40), &daily_spec()).expect("extract");
        assert_eq!(folds.len(), 1);
        // Exactly 37 days fits, because coverage ends at day 37.
        assert_eq!(
            extract_folds(&daily_bars(37), &daily_spec())
                .expect("extract")
                .len(),
            1
        );
        assert!(extract_folds(&[], &daily_spec())
            .expect("empty ok")
            .is_empty());
    }

    #[test]
    fn gap_marks_fold_incomplete_but_still_extracts() {
        let mut rows = daily_bars(60);
        rows.remove(35); // Missing bar inside fold 0's test window.
        let spec = daily_spec();
        let folds = extract_folds(&rows, &spec).expect("extract folds");
        assert_eq!(folds[0].train_len(), 30);
        assert_eq!(folds[0].test_len(), 6);
        assert!(!folds[0].is_complete(&spec));
    }

    #[test]
    fn duplicate_or_unordered_bars_are_rejected() {
        let rows = vec![bar(0), bar(DAY_MS), bar(DAY_MS)];
        let err = extract_folds(&rows, &daily_spec()).expect_err("duplicate");
        assert!(matches!(
            err,
            SliceError::NotStrictlyIncreasing { index: 2, .. }
        ));
        assert!(err.to_string().contains("not after"));
    }

    #[test]
    fn warmup_precedes_window_and_clamps_at_start() {
        let rows = daily_bars(50);
        let (warmup, main) = range_with_warmup(&rows, 30 * DAY_MS, 37 * DAY_MS, 10).expect("range");
        assert_eq!(warmup, 20..30);
        assert_eq!(main, 30..37);
        let (clamped, _) = range_with_warmup(&rows, 5 * DAY_MS, 7 * DAY_MS, 200).expect("range");
        assert_eq!(clamped, 0..5);
    }

    #[test]
    fn fold_at_and_default_spec_geometry() {
        let rows = daily_bars(365);
        let spec = daily_spec();
        let fold = extract_fold_at(&rows, &spec, 1)
            .expect("extract")
            .expect("fold 1");
        assert_eq!(fold.train_start_ms, 7 * DAY_MS);
        assert!(extract_fold_at(&rows, &spec, 47)
            .expect("extract")
            .is_none());
        let step5 = FoldSpec::walk_forward_15m();
        assert_eq!(step5.expected_train_bars(), 2_880);
        assert_eq!(step5.expected_test_bars(), 672);
        assert_eq!(coverage_end_ms(&rows, DAY_MS), Some(365 * DAY_MS));
        assert_eq!(coverage_end_ms(&[], DAY_MS), None);
        assert_eq!(lower_bound(&rows, 10 * DAY_MS + 1), 11);
    }
}
