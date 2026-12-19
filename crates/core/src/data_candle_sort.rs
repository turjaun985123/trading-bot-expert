//! Sorting candles by open time and verifying strictly monotonic timestamps.
//!
//! Market-data feeds, fixture files, and replay sources do not always deliver
//! candles in chronological order. Indicators such as a moving-average
//! crossover assume the opposite: each candle must open strictly after the
//! previous one, with no duplicates and no steps backwards. Feeding an
//! unsorted or duplicated series into such a calculation would silently
//! produce signals from a scrambled history.
//!
//! This module is pure logic over an in-memory slice. It performs no network
//! or file I/O, holds no credentials, and makes no claim about the quality
//! or profitability of any strategy built on top of it. Callers fetch or
//! load candles elsewhere, then use the helpers here to order them and to
//! prove the ordering before further processing.
//!
//! Timestamps are milliseconds since the Unix epoch, matching the
//! `open_time` convention of common kline payloads (for example a 15-minute
//! BTCUSDT series, where consecutive open times differ by `900_000` ms).
//! The helpers themselves are timeframe-agnostic; the uniform-step check
//! takes the expected step as a parameter.

use std::cmp::Ordering;
use std::fmt;

/// One OHLCV candle, identified for ordering purposes by `open_time_ms`.
///
/// This is a small standalone type so the module has no dependency on other
/// project modules. Price and volume fields are carried along untouched by
/// every sorting helper; only `open_time_ms` decides the order.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Candle {
    /// Candle open time, milliseconds since the Unix epoch.
    pub open_time_ms: i64,
    /// Opening price.
    pub open: f64,
    /// Highest traded price during the candle.
    pub high: f64,
    /// Lowest traded price during the candle.
    pub low: f64,
    /// Closing price.
    pub close: f64,
    /// Traded volume during the candle.
    pub volume: f64,
    /// Candle close time, milliseconds since the Unix epoch.
    pub close_time_ms: i64,
}

impl Candle {
    /// Creates a candle from all of its fields.
    ///
    /// No validation is performed here: ordering checks live in
    /// [`verify_strictly_monotonic`] and price sanity checks belong to a
    /// validation layer. Keeping construction total means malformed input
    /// can be represented and then reported, rather than panicking.
    pub fn new(
        open_time_ms: i64,
        open: f64,
        high: f64,
        low: f64,
        close: f64,
        volume: f64,
        close_time_ms: i64,
    ) -> Self {
        Self {
            open_time_ms,
            open,
            high,
            low,
            close,
            volume,
            close_time_ms,
        }
    }

    /// Creates a flat candle at `open_time_ms` with every price set to
    /// `price`, zero volume, and `close_time_ms == open_time_ms`.
    ///
    /// Handy for synthetic fixtures and tests where only the timestamp
    /// ordering matters.
    pub fn flat(open_time_ms: i64, price: f64) -> Self {
        Self::new(open_time_ms, price, price, price, price, 0.0, open_time_ms)
    }
}

/// Direction in which candles can be sorted by open time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum SortOrder {
    /// Oldest candle first; the order indicators expect.
    #[default]
    Ascending,
    /// Newest candle first; useful for "most recent first" displays.
    Descending,
}

/// Why a pair of adjacent candles breaks strict monotonicity.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ViolationKind {
    /// Two adjacent candles share the same open time.
    Duplicate,
    /// A candle opens before its predecessor.
    OutOfOrder,
}

impl fmt::Display for ViolationKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Duplicate => write!(f, "duplicate open time"),
            Self::OutOfOrder => write!(f, "open time goes backwards"),
        }
    }
}

/// The first adjacent pair that breaks strictly increasing open times.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct MonotonicViolation {
    /// Index of the offending candle (the second of the pair).
    pub index: usize,
    /// Open time of the candle at `index - 1`.
    pub previous_open_time_ms: i64,
    /// Open time of the candle at `index`.
    pub open_time_ms: i64,
    /// Whether the pair is a duplicate or a step backwards.
    pub kind: ViolationKind,
}

impl MonotonicViolation {
    /// Signed gap `open_time_ms - previous_open_time_ms` in milliseconds.
    ///
    /// Computed in `i128` so extreme timestamps (near `i64::MIN` /
    /// `i64::MAX`) cannot overflow. The result is `0` for a duplicate and
    /// negative for an out-of-order pair.
    pub fn delta_ms(&self) -> i128 {
        i128::from(self.open_time_ms) - i128::from(self.previous_open_time_ms)
    }

    /// Returns `true` when the violation is a duplicated open time.
    pub fn is_duplicate(&self) -> bool {
        self.kind == ViolationKind::Duplicate
    }
}

impl fmt::Display for MonotonicViolation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} at index {}: open_time_ms {} does not follow {}",
            self.kind, self.index, self.open_time_ms, self.previous_open_time_ms
        )
    }
}

/// Error returned when a candle series fails an ordering check.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MonotonicError {
    /// Adjacent open times are not strictly increasing.
    Violation(MonotonicViolation),
    /// The expected uniform step was zero or negative.
    InvalidStep {
        /// The rejected step, in milliseconds.
        step_ms: i64,
    },
    /// A candle does not open exactly one step after its predecessor.
    StepMismatch {
        /// Index of the candle that opened at the wrong time.
        index: usize,
        /// Open time of the candle at `index - 1`.
        previous_open_time_ms: i64,
        /// Open time the candle at `index` was expected to have.
        expected_open_time_ms: i64,
        /// Open time the candle at `index` actually has.
        actual_open_time_ms: i64,
    },
    /// Adding the step to the previous open time overflowed `i64`.
    StepOverflow {
        /// Index of the candle whose expected open time overflowed.
        index: usize,
        /// Open time of the candle at `index - 1`.
        previous_open_time_ms: i64,
        /// The step that could not be added, in milliseconds.
        step_ms: i64,
    },
}

impl fmt::Display for MonotonicError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Violation(violation) => write!(f, "{violation}"),
            Self::InvalidStep { step_ms } => {
                write!(f, "step must be positive, got {step_ms} ms")
            }
            Self::StepMismatch {
                index,
                previous_open_time_ms,
                expected_open_time_ms,
                actual_open_time_ms,
            } => write!(
                f,
                "step mismatch at index {index}: expected open_time_ms \
                 {expected_open_time_ms} after {previous_open_time_ms}, \
                 got {actual_open_time_ms}"
            ),
            Self::StepOverflow {
                index,
                previous_open_time_ms,
                step_ms,
            } => write!(
                f,
                "step overflow at index {index}: {previous_open_time_ms} + {step_ms} ms \
                 exceeds the i64 range"
            ),
        }
    }
}

impl std::error::Error for MonotonicError {}

/// Summary of a successful [`sort_and_verify`] call.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SortReport {
    /// Number of candles in the series.
    pub candle_count: usize,
    /// Whether the input was already strictly increasing before sorting.
    pub was_already_sorted: bool,
    /// Open time of the first candle, or `None` for an empty series.
    pub first_open_time_ms: Option<i64>,
    /// Open time of the last candle, or `None` for an empty series.
    pub last_open_time_ms: Option<i64>,
    /// `last - first` open time in milliseconds, computed in `i128` so it
    /// cannot overflow. `None` for an empty series, `Some(0)` for one candle.
    pub span_ms: Option<i128>,
}

impl SortReport {
    /// Number of candles in the series.
    pub fn len(&self) -> usize {
        self.candle_count
    }

    /// Returns `true` when the series contained no candles.
    pub fn is_empty(&self) -> bool {
        self.candle_count == 0
    }
}

/// Sorts candles in place, oldest first, by `open_time_ms`.
///
/// The sort is stable: candles that share an open time keep their original
/// relative order, which lets a caller decide afterwards which duplicate to
/// keep. Sorting alone does not remove duplicates; pair it with
/// [`verify_strictly_monotonic`] or [`sort_and_verify`] to prove the result
/// is strictly increasing.
pub fn sort_candles_by_open_time(candles: &mut [Candle]) {
    candles.sort_by_key(|candle| candle.open_time_ms);
}

/// Sorts candles in place, newest first, by `open_time_ms`.
///
/// The sort is stable, so equal open times keep their original relative
/// order. This direction is for presentation; indicator math should use
/// [`sort_candles_by_open_time`].
pub fn sort_candles_by_open_time_desc(candles: &mut [Candle]) {
    candles.sort_by(|a, b| b.open_time_ms.cmp(&a.open_time_ms));
}

/// Sorts candles in place in the requested `order`.
pub fn sort_candles(candles: &mut [Candle], order: SortOrder) {
    match order {
        SortOrder::Ascending => sort_candles_by_open_time(candles),
        SortOrder::Descending => sort_candles_by_open_time_desc(candles),
    }
}

/// Returns a new vector with the candles sorted oldest first, leaving the
/// input slice untouched.
pub fn sorted_candles(candles: &[Candle]) -> Vec<Candle> {
    let mut sorted = candles.to_vec();
    sort_candles_by_open_time(&mut sorted);
    sorted
}

/// Sorts candles oldest first with a deterministic tie-break.
///
/// Primary key is `open_time_ms`; ties are broken by `close_time_ms`, then
/// by the bit patterns of `close` and `volume`. Two runs over the same
/// multiset of candles therefore produce byte-identical orderings even when
/// duplicates exist, which is useful for reproducible fixtures and replay.
/// Float bit patterns are compared (never float equality), so `NaN` prices
/// still order consistently instead of panicking or behaving arbitrarily.
pub fn sort_candles_deterministic(candles: &mut [Candle]) {
    candles.sort_by(|a, b| {
        a.open_time_ms
            .cmp(&b.open_time_ms)
            .then_with(|| a.close_time_ms.cmp(&b.close_time_ms))
            .then_with(|| a.close.to_bits().cmp(&b.close.to_bits()))
            .then_with(|| a.volume.to_bits().cmp(&b.volume.to_bits()))
    });
}

/// Returns `true` when every candle opens strictly after its predecessor.
///
/// Empty and single-candle series are trivially strictly monotonic. Any
/// duplicate open time or step backwards makes the result `false`.
pub fn is_strictly_monotonic(candles: &[Candle]) -> bool {
    first_violation(candles).is_none()
}

/// Returns `true` when open times never decrease (duplicates allowed).
pub fn is_non_decreasing(candles: &[Candle]) -> bool {
    candles
        .windows(2)
        .all(|pair| pair[1].open_time_ms >= pair[0].open_time_ms)
}

/// Returns `true` when every candle opens strictly before its predecessor.
pub fn is_strictly_decreasing(candles: &[Candle]) -> bool {
    candles
        .windows(2)
        .all(|pair| pair[1].open_time_ms < pair[0].open_time_ms)
}

/// Finds the first adjacent pair that breaks strictly increasing open times.
///
/// Returns `None` for empty, single-candle, and strictly monotonic series.
pub fn first_violation(candles: &[Candle]) -> Option<MonotonicViolation> {
    for (index, pair) in candles.windows(2).enumerate() {
        let previous = pair[0].open_time_ms;
        let current = pair[1].open_time_ms;
        let kind = match current.cmp(&previous) {
            Ordering::Greater => continue,
            Ordering::Equal => ViolationKind::Duplicate,
            Ordering::Less => ViolationKind::OutOfOrder,
        };
        return Some(MonotonicViolation {
            index: index + 1,
            previous_open_time_ms: previous,
            open_time_ms: current,
            kind,
        });
    }
    None
}

/// Counts adjacent pairs that break strictly increasing open times.
///
/// A series with one candle moved far out of place can produce two
/// violations (one entering the displaced candle, one leaving it), so this
/// is a measure of disorder, not a count of misplaced candles.
pub fn count_violations(candles: &[Candle]) -> usize {
    candles
        .windows(2)
        .filter(|pair| pair[1].open_time_ms <= pair[0].open_time_ms)
        .count()
}

/// Verifies that open times are strictly increasing.
///
/// On failure the error describes the first offending pair, including its
/// index, so the caller can point at the exact candle in a fixture or log.
pub fn verify_strictly_monotonic(candles: &[Candle]) -> Result<(), MonotonicError> {
    match first_violation(candles) {
        Some(violation) => Err(MonotonicError::Violation(violation)),
        None => Ok(()),
    }
}

/// Verifies strictly increasing open times for a bare timestamp slice.
///
/// Same contract as [`verify_strictly_monotonic`], for callers that have
/// already extracted open times into their own vector.
pub fn verify_timestamps_strictly_monotonic(timestamps_ms: &[i64]) -> Result<(), MonotonicError> {
    for (index, pair) in timestamps_ms.windows(2).enumerate() {
        let previous = pair[0];
        let current = pair[1];
        let kind = match current.cmp(&previous) {
            Ordering::Greater => continue,
            Ordering::Equal => ViolationKind::Duplicate,
            Ordering::Less => ViolationKind::OutOfOrder,
        };
        return Err(MonotonicError::Violation(MonotonicViolation {
            index: index + 1,
            previous_open_time_ms: previous,
            open_time_ms: current,
            kind,
        }));
    }
    Ok(())
}

/// Verifies that consecutive candles open exactly `step_ms` apart.
///
/// This is the check a fixed-timeframe series should pass: for 15-minute
/// candles, `step_ms` is `900_000`. A gap (missing candle), a duplicate, or
/// an off-grid timestamp all surface as [`MonotonicError::StepMismatch`]
/// naming the expected and actual open times. A non-positive step is
/// rejected as [`MonotonicError::InvalidStep`] instead of being treated as
/// a vacuous pass. Empty and single-candle series pass for any positive
/// step, since there is no gap to check.
pub fn verify_uniform_step(candles: &[Candle], step_ms: i64) -> Result<(), MonotonicError> {
    if step_ms <= 0 {
        return Err(MonotonicError::InvalidStep { step_ms });
    }
    for (index, pair) in candles.windows(2).enumerate() {
        let previous = pair[0].open_time_ms;
        let actual = pair[1].open_time_ms;
        let expected = previous
            .checked_add(step_ms)
            .ok_or(MonotonicError::StepOverflow {
                index: index + 1,
                previous_open_time_ms: previous,
                step_ms,
            })?;
        if actual != expected {
            return Err(MonotonicError::StepMismatch {
                index: index + 1,
                previous_open_time_ms: previous,
                expected_open_time_ms: expected,
                actual_open_time_ms: actual,
            });
        }
    }
    Ok(())
}

/// Sorts candles oldest first, then verifies strict monotonicity.
///
/// This is the one-call gate before indicator math: after it returns `Ok`,
/// the slice is guaranteed strictly increasing. If duplicates exist the
/// slice is still left sorted, but the error reports the first duplicate so
/// the caller can deduplicate and retry. The report records whether the
/// input was already in order, which is useful telemetry for spotting a
/// feed that has started delivering candles out of order.
pub fn sort_and_verify(candles: &mut [Candle]) -> Result<SortReport, MonotonicError> {
    let was_already_sorted = is_strictly_monotonic(candles);
    sort_candles_by_open_time(candles);
    verify_strictly_monotonic(candles)?;
    let first_open_time_ms = candles.first().map(|candle| candle.open_time_ms);
    let last_open_time_ms = candles.last().map(|candle| candle.open_time_ms);
    let span_ms = match (first_open_time_ms, last_open_time_ms) {
        (Some(first), Some(last)) => Some(i128::from(last) - i128::from(first)),
        _ => None,
    };
    Ok(SortReport {
        candle_count: candles.len(),
        was_already_sorted,
        first_open_time_ms,
        last_open_time_ms,
        span_ms,
    })
}

/// Sorts oldest first and removes duplicate open times, keeping the first
/// candle seen for each timestamp.
///
/// Because the sort is stable, "first" means first in the original input
/// among candles sharing a timestamp. Returns how many candles were
/// removed. Afterwards the vector is strictly monotonic.
pub fn sort_and_dedupe_keep_first(candles: &mut Vec<Candle>) -> usize {
    sort_candles_by_open_time(candles);
    let original_len = candles.len();
    let mut retained: Vec<Candle> = Vec::with_capacity(original_len);
    for candle in candles.iter() {
        let is_duplicate = retained
            .last()
            .is_some_and(|last| last.open_time_ms == candle.open_time_ms);
        if !is_duplicate {
            retained.push(*candle);
        }
    }
    let removed = original_len.saturating_sub(retained.len());
    *candles = retained;
    removed
}

/// Sorts oldest first and removes duplicate open times, keeping the last
/// candle seen for each timestamp.
///
/// Keeping the last copy suits feeds that re-send a corrected candle: the
/// newest revision wins. Returns how many candles were removed. Afterwards
/// the vector is strictly monotonic.
pub fn sort_and_dedupe_keep_last(candles: &mut Vec<Candle>) -> usize {
    sort_candles_by_open_time(candles);
    let original_len = candles.len();
    let mut retained: Vec<Candle> = Vec::with_capacity(original_len);
    for candle in candles.iter() {
        match retained.last_mut() {
            Some(last) if last.open_time_ms == candle.open_time_ms => {
                *last = *candle;
            }
            _ => retained.push(*candle),
        }
    }
    let removed = original_len.saturating_sub(retained.len());
    *candles = retained;
    removed
}

/// Returns every open time that appears more than once, in ascending order.
///
/// The input does not need to be sorted. Each duplicated timestamp is listed
/// once, however many copies exist.
pub fn duplicate_open_times(candles: &[Candle]) -> Vec<i64> {
    let mut times: Vec<i64> = candles.iter().map(|candle| candle.open_time_ms).collect();
    times.sort_unstable();
    let mut duplicates: Vec<i64> = Vec::new();
    for pair in times.windows(2) {
        if pair[0] == pair[1] && duplicates.last() != Some(&pair[0]) {
            duplicates.push(pair[0]);
        }
    }
    duplicates
}

/// Returns `true` when any open time appears more than once.
pub fn has_duplicate_open_times(candles: &[Candle]) -> bool {
    !duplicate_open_times(candles).is_empty()
}

/// Extracts the open times in slice order, without sorting.
///
/// Pair with [`verify_timestamps_strictly_monotonic`] or feed into a
/// downstream time axis.
pub fn open_times(candles: &[Candle]) -> Vec<i64> {
    candles.iter().map(|candle| candle.open_time_ms).collect()
}

/// Index at which a candle with `open_time_ms` would be inserted to keep an
/// ascending series sorted.
///
/// Assumes `candles` is already sorted ascending (the result is unspecified
/// otherwise, but never panics). If the timestamp already exists, the index
/// of the existing candle is returned, so `insertion_index` doubles as a
/// lookup position.
pub fn insertion_index(candles: &[Candle], open_time_ms: i64) -> usize {
    candles.partition_point(|candle| candle.open_time_ms < open_time_ms)
}

/// Returns `true` when a candle with `open_time_ms` exists in an ascending
/// series, using binary search.
pub fn contains_open_time(candles: &[Candle], open_time_ms: i64) -> bool {
    candles
        .binary_search_by_key(&open_time_ms, |candle| candle.open_time_ms)
        .is_ok()
}

/// Finds the candle with `open_time_ms` in an ascending series, if present.
pub fn find_by_open_time(candles: &[Candle], open_time_ms: i64) -> Option<&Candle> {
    let index = candles
        .binary_search_by_key(&open_time_ms, |candle| candle.open_time_ms)
        .ok()?;
    candles.get(index)
}

#[cfg(test)]
mod tests {
    use super::*;

    const STEP_15M_MS: i64 = 900_000;
    const BASE_MS: i64 = 1_700_000_100_000;

    fn candle_at(offset_steps: i64, close: f64) -> Candle {
        Candle::flat(BASE_MS + offset_steps * STEP_15M_MS, close)
    }

    fn times(candles: &[Candle]) -> Vec<i64> {
        open_times(candles)
    }

    #[test]
    fn sorts_unsorted_candles_oldest_first() {
        let mut candles = vec![candle_at(2, 30.0), candle_at(0, 10.0), candle_at(1, 20.0)];
        sort_candles_by_open_time(&mut candles);
        assert_eq!(
            times(&candles),
            vec![BASE_MS, BASE_MS + STEP_15M_MS, BASE_MS + 2 * STEP_15M_MS]
        );
        assert!((candles[0].close - 10.0).abs() < 1e-9);
        assert!((candles[2].close - 30.0).abs() < 1e-9);
        assert!(is_strictly_monotonic(&candles));
    }

    #[test]
    fn sorted_candles_leaves_input_untouched() {
        let candles = vec![candle_at(1, 20.0), candle_at(0, 10.0)];
        let sorted = sorted_candles(&candles);
        assert_eq!(times(&candles), vec![BASE_MS + STEP_15M_MS, BASE_MS]);
        assert_eq!(times(&sorted), vec![BASE_MS, BASE_MS + STEP_15M_MS]);
    }

    #[test]
    fn stable_sort_preserves_duplicate_order() {
        let mut candles = vec![candle_at(0, 1.0), candle_at(0, 2.0), candle_at(0, 3.0)];
        sort_candles_by_open_time(&mut candles);
        let closes: Vec<f64> = candles.iter().map(|candle| candle.close).collect();
        assert_eq!(closes.len(), 3);
        assert!((closes[0] - 1.0).abs() < 1e-9);
        assert!((closes[1] - 2.0).abs() < 1e-9);
        assert!((closes[2] - 3.0).abs() < 1e-9);
    }

    #[test]
    fn empty_and_single_are_strictly_monotonic() {
        let empty: Vec<Candle> = Vec::new();
        assert!(is_strictly_monotonic(&empty));
        assert_eq!(verify_strictly_monotonic(&empty), Ok(()));
        assert_eq!(first_violation(&empty), None);
        assert_eq!(count_violations(&empty), 0);

        let single = vec![candle_at(0, 10.0)];
        assert!(is_strictly_monotonic(&single));
        assert_eq!(verify_strictly_monotonic(&single), Ok(()));
    }

    #[test]
    fn duplicate_is_reported_with_index_and_kind() {
        let candles = vec![candle_at(0, 10.0), candle_at(1, 20.0), candle_at(1, 21.0)];
        assert!(!is_strictly_monotonic(&candles));
        assert!(is_non_decreasing(&candles));
        let violation = first_violation(&candles).expect("duplicate must be found");
        assert_eq!(violation.index, 2);
        assert_eq!(violation.kind, ViolationKind::Duplicate);
        assert!(violation.is_duplicate());
        assert_eq!(violation.delta_ms(), 0);
        assert_eq!(
            verify_strictly_monotonic(&candles),
            Err(MonotonicError::Violation(violation))
        );
    }

    #[test]
    fn out_of_order_is_reported_and_counted() {
        let candles = vec![candle_at(0, 10.0), candle_at(2, 30.0), candle_at(1, 20.0)];
        let violation = first_violation(&candles).expect("step backwards must be found");
        assert_eq!(violation.index, 2);
        assert_eq!(violation.kind, ViolationKind::OutOfOrder);
        assert_eq!(violation.delta_ms(), -i128::from(STEP_15M_MS));
        assert_eq!(count_violations(&candles), 1);
        assert!(!is_non_decreasing(&candles));
    }

    #[test]
    fn sort_and_verify_reports_prior_disorder_and_span() {
        let mut candles = vec![candle_at(2, 30.0), candle_at(0, 10.0), candle_at(1, 20.0)];
        let report = sort_and_verify(&mut candles).expect("distinct times must verify");
        assert_eq!(report.len(), 3);
        assert!(!report.is_empty());
        assert!(!report.was_already_sorted);
        assert_eq!(report.first_open_time_ms, Some(BASE_MS));
        assert_eq!(report.last_open_time_ms, Some(BASE_MS + 2 * STEP_15M_MS));
        assert_eq!(report.span_ms, Some(i128::from(2 * STEP_15M_MS)));
        assert!(is_strictly_monotonic(&candles));

        let mut ordered = vec![candle_at(0, 10.0), candle_at(1, 20.0)];
        let report = sort_and_verify(&mut ordered).expect("ordered input must verify");
        assert!(report.was_already_sorted);
    }

    #[test]
    fn sort_and_verify_rejects_duplicates_but_leaves_sorted() {
        let mut candles = vec![candle_at(1, 20.0), candle_at(0, 10.0), candle_at(1, 21.0)];
        let error = sort_and_verify(&mut candles).expect_err("duplicate must fail");
        match error {
            MonotonicError::Violation(violation) => {
                assert_eq!(violation.kind, ViolationKind::Duplicate);
                assert_eq!(violation.index, 2);
            }
            other => panic!("expected violation, got {other}"),
        }
        assert!(is_non_decreasing(&candles));
    }

    #[test]
    fn sort_and_verify_empty_series() {
        let mut candles: Vec<Candle> = Vec::new();
        let report = sort_and_verify(&mut candles).expect("empty must verify");
        assert!(report.is_empty());
        assert_eq!(report.first_open_time_ms, None);
        assert_eq!(report.last_open_time_ms, None);
        assert_eq!(report.span_ms, None);
        assert!(report.was_already_sorted);
    }

    #[test]
    fn uniform_step_accepts_15m_grid_and_rejects_gap() {
        let candles = vec![candle_at(0, 10.0), candle_at(1, 20.0), candle_at(2, 30.0)];
        assert_eq!(verify_uniform_step(&candles, STEP_15M_MS), Ok(()));

        let gapped = vec![candle_at(0, 10.0), candle_at(2, 30.0)];
        assert_eq!(
            verify_uniform_step(&gapped, STEP_15M_MS),
            Err(MonotonicError::StepMismatch {
                index: 1,
                previous_open_time_ms: BASE_MS,
                expected_open_time_ms: BASE_MS + STEP_15M_MS,
                actual_open_time_ms: BASE_MS + 2 * STEP_15M_MS,
            })
        );
    }

    #[test]
    fn uniform_step_rejects_non_positive_step() {
        let candles = vec![candle_at(0, 10.0), candle_at(1, 20.0)];
        assert_eq!(
            verify_uniform_step(&candles, 0),
            Err(MonotonicError::InvalidStep { step_ms: 0 })
        );
        assert_eq!(
            verify_uniform_step(&candles, -STEP_15M_MS),
            Err(MonotonicError::InvalidStep {
                step_ms: -STEP_15M_MS,
            })
        );
        assert_eq!(verify_uniform_step(&[], STEP_15M_MS), Ok(()));
    }

    #[test]
    fn dedupe_keep_first_and_keep_last() {
        let mut first = vec![candle_at(1, 20.0), candle_at(0, 10.0), candle_at(1, 99.0)];
        assert_eq!(sort_and_dedupe_keep_first(&mut first), 1);
        assert_eq!(times(&first), vec![BASE_MS, BASE_MS + STEP_15M_MS]);
        assert!((first[1].close - 20.0).abs() < 1e-9);
        assert!(is_strictly_monotonic(&first));

        let mut last = vec![candle_at(1, 20.0), candle_at(0, 10.0), candle_at(1, 99.0)];
        assert_eq!(sort_and_dedupe_keep_last(&mut last), 1);
        assert!((last[1].close - 99.0).abs() < 1e-9);
        assert!(is_strictly_monotonic(&last));

        let mut empty: Vec<Candle> = Vec::new();
        assert_eq!(sort_and_dedupe_keep_first(&mut empty), 0);
        assert_eq!(sort_and_dedupe_keep_last(&mut empty), 0);
    }

    #[test]
    fn duplicate_open_times_are_listed_once_ascending() {
        let candles = vec![
            candle_at(2, 30.0),
            candle_at(0, 10.0),
            candle_at(2, 31.0),
            candle_at(2, 32.0),
            candle_at(0, 11.0),
            candle_at(1, 20.0),
        ];
        assert_eq!(
            duplicate_open_times(&candles),
            vec![BASE_MS, BASE_MS + 2 * STEP_15M_MS]
        );
        assert!(has_duplicate_open_times(&candles));
        assert!(!has_duplicate_open_times(&[candle_at(0, 10.0)]));
        assert!(!has_duplicate_open_times(&[]));
    }

    #[test]
    fn descending_sort_and_decreasing_check() {
        let mut candles = vec![candle_at(0, 10.0), candle_at(2, 30.0), candle_at(1, 20.0)];
        sort_candles(&mut candles, SortOrder::Descending);
        assert_eq!(
            times(&candles),
            vec![BASE_MS + 2 * STEP_15M_MS, BASE_MS + STEP_15M_MS, BASE_MS]
        );
        assert!(is_strictly_decreasing(&candles));
        assert_eq!(SortOrder::default(), SortOrder::Ascending);
    }

    #[test]
    fn insertion_index_and_lookup_on_sorted_series() {
        let candles = vec![candle_at(0, 10.0), candle_at(2, 30.0), candle_at(3, 40.0)];
        assert_eq!(insertion_index(&candles, BASE_MS - STEP_15M_MS), 0);
        assert_eq!(insertion_index(&candles, BASE_MS + STEP_15M_MS), 1);
        assert_eq!(insertion_index(&candles, BASE_MS + 2 * STEP_15M_MS), 1);
        assert_eq!(insertion_index(&candles, BASE_MS + 9 * STEP_15M_MS), 3);
        assert_eq!(insertion_index(&[], BASE_MS), 0);

        assert!(contains_open_time(&candles, BASE_MS + 2 * STEP_15M_MS));
        assert!(!contains_open_time(&candles, BASE_MS + STEP_15M_MS));
        let found = find_by_open_time(&candles, BASE_MS + 3 * STEP_15M_MS)
            .expect("existing candle must be found");
        assert!((found.close - 40.0).abs() < 1e-9);
        assert_eq!(find_by_open_time(&candles, BASE_MS + STEP_15M_MS), None);
    }

    #[test]
    fn extreme_timestamps_do_not_overflow() {
        let candles = vec![Candle::flat(i64::MIN, 1.0), Candle::flat(i64::MAX, 2.0)];
        assert!(is_strictly_monotonic(&candles));
        assert_eq!(
            verify_uniform_step(&candles, STEP_15M_MS),
            Err(MonotonicError::StepMismatch {
                index: 1,
                previous_open_time_ms: i64::MIN,
                expected_open_time_ms: i64::MIN + STEP_15M_MS,
                actual_open_time_ms: i64::MAX,
            })
        );

        let near_max = vec![Candle::flat(i64::MAX - 1, 1.0), Candle::flat(i64::MAX, 2.0)];
        assert_eq!(
            verify_uniform_step(&near_max, STEP_15M_MS),
            Err(MonotonicError::StepOverflow {
                index: 1,
                previous_open_time_ms: i64::MAX - 1,
                step_ms: STEP_15M_MS,
            })
        );

        let reversed = vec![Candle::flat(i64::MAX, 2.0), Candle::flat(i64::MIN, 1.0)];
        let violation = first_violation(&reversed).expect("reversed extremes must violate");
        assert_eq!(
            violation.delta_ms(),
            i128::from(i64::MIN) - i128::from(i64::MAX)
        );

        let mut extremes = reversed.clone();
        let report = sort_and_verify(&mut extremes).expect("sorted extremes must verify");
        assert_eq!(
            report.span_ms,
            Some(i128::from(i64::MAX) - i128::from(i64::MIN))
        );
    }

    #[test]
    fn timestamps_slice_variant_matches_candle_variant() {
        assert_eq!(
            verify_timestamps_strictly_monotonic(&[BASE_MS, BASE_MS + STEP_15M_MS]),
            Ok(())
        );
        let error = verify_timestamps_strictly_monotonic(&[BASE_MS, BASE_MS])
            .expect_err("duplicate timestamps must fail");
        match error {
            MonotonicError::Violation(violation) => {
                assert_eq!(violation.index, 1);
                assert_eq!(violation.kind, ViolationKind::Duplicate);
            }
            other => panic!("expected violation, got {other}"),
        }
        assert_eq!(verify_timestamps_strictly_monotonic(&[]), Ok(()));
    }

    #[test]
    fn deterministic_sort_breaks_ties_consistently() {
        let mut a = vec![candle_at(0, 2.0), candle_at(0, 1.0), candle_at(1, 3.0)];
        let mut b = vec![candle_at(1, 3.0), candle_at(0, 1.0), candle_at(0, 2.0)];
        sort_candles_deterministic(&mut a);
        sort_candles_deterministic(&mut b);
        assert_eq!(times(&a), times(&b));
        assert!((a[0].close - 1.0).abs() < 1e-9);
        assert!((a[1].close - 2.0).abs() < 1e-9);
        assert!((b[0].close - 1.0).abs() < 1e-9);
        assert!((b[1].close - 2.0).abs() < 1e-9);
    }

    #[test]
    fn error_messages_name_the_problem() {
        let violation = MonotonicViolation {
            index: 2,
            previous_open_time_ms: BASE_MS,
            open_time_ms: BASE_MS,
            kind: ViolationKind::Duplicate,
        };
        let text = MonotonicError::Violation(violation).to_string();
        assert!(text.contains("duplicate"));
        assert!(text.contains("index 2"));
        let text = MonotonicError::InvalidStep { step_ms: 0 }.to_string();
        assert!(text.contains("positive"));
    }
}
