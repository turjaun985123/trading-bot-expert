//! Pagination planning for Binance Spot klines fetching.
//!
//! The klines endpoint returns at most `limit` candles per request (1000 at
//! most), so fetching a long history means splitting a time range into a
//! sequence of windows, each covering at most `limit` candle open times.
//! This module is the pure planner for that split: given a half-open range
//! `[start_ms, end_ms)`, a candle interval, and a per-request limit, it
//! produces the ordered windows to request, plus a cursor for walking them
//! one at a time and resuming after a partially received batch.
//!
//! Ranges are half-open internally because that makes windows tile without
//! gaps or overlaps: each window starts exactly where the previous one ended.
//! [`KlineWindow::binance_end_time_inclusive_ms`] converts a window end to
//! the inclusive `endTime` the endpoint expects.
//!
//! Pure logic only: no network, no file I/O, no API keys. The planner is
//! used with the Binance Spot testnet; it builds no URLs and names no hosts.

use std::fmt;

/// Smallest accepted per-request kline limit.
pub const MIN_KLINES_LIMIT: u32 = 1;
/// Largest per-request kline limit the endpoint accepts.
pub const MAX_KLINES_LIMIT: u32 = 1000;
/// The endpoint's default per-request kline limit.
pub const DEFAULT_KLINES_LIMIT: u32 = 500;
/// Milliseconds in the 15-minute candle interval (the Step 3 timeframe).
pub const INTERVAL_15M_MS: i64 = 900_000;
/// Safety cap on planned windows, so a typo'd range cannot allocate forever.
pub const MAX_PLANNED_WINDOWS: usize = 100_000;

/// How a requested range is snapped to candle-interval boundaries.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RangeAlignment {
    /// Use the range exactly as given; `start_ms` is the first candle open.
    #[default]
    Exact,
    /// Move the start down to the previous interval boundary only.
    AlignStartDown,
    /// Move the start down and the end up to interval boundaries, so the
    /// plan covers every candle that overlaps the requested range.
    AlignRange,
}

/// Why a pagination plan could not be built.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PaginationError {
    /// The candle interval was zero or negative.
    InvalidInterval {
        /// The offending interval in milliseconds.
        interval_ms: i64,
    },
    /// The per-request limit was outside `1..=1000`.
    InvalidLimit {
        /// The offending limit.
        limit: u32,
    },
    /// The range was empty or ended before it started.
    EmptyOrReversedRange {
        /// Requested range start in milliseconds.
        start_ms: i64,
        /// Requested range end (exclusive) in milliseconds.
        end_ms: i64,
    },
    /// A candle count of zero was requested where at least one is required.
    InvalidCandleCount {
        /// The offending candle count.
        count: u64,
    },
    /// The range would need more windows than [`MAX_PLANNED_WINDOWS`].
    TooManyWindows {
        /// Windows the range would require.
        requested_windows: u64,
        /// The cap that was exceeded.
        max_windows: usize,
    },
    /// A computed timestamp fell outside the `i64` millisecond range.
    Overflow,
}

impl fmt::Display for PaginationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PaginationError::InvalidInterval { interval_ms } => {
                write!(f, "invalid candle interval: {interval_ms} ms")
            }
            PaginationError::InvalidLimit { limit } => {
                write!(
                    f,
                    "invalid kline limit {limit}: must be {MIN_KLINES_LIMIT}..={MAX_KLINES_LIMIT}"
                )
            }
            PaginationError::EmptyOrReversedRange { start_ms, end_ms } => {
                write!(f, "empty or reversed range [{start_ms}, {end_ms})")
            }
            PaginationError::InvalidCandleCount { count } => {
                write!(f, "invalid candle count: {count}")
            }
            PaginationError::TooManyWindows {
                requested_windows,
                max_windows,
            } => {
                write!(
                    f,
                    "range needs {requested_windows} windows, cap is {max_windows}"
                )
            }
            PaginationError::Overflow => write!(f, "timestamp arithmetic overflowed"),
        }
    }
}

impl std::error::Error for PaginationError {}

/// Clamps a limit into the accepted `1..=1000` range instead of rejecting it.
pub fn normalize_limit(limit: u32) -> u32 {
    limit.clamp(MIN_KLINES_LIMIT, MAX_KLINES_LIMIT)
}

/// Largest interval boundary at or before `value_ms`, or `None` for a
/// non-positive interval or on overflow. Boundaries are epoch-aligned, which
/// is how candle open times are aligned for minute/hour/day intervals.
pub fn align_down_ms(value_ms: i64, interval_ms: i64) -> Option<i64> {
    if interval_ms <= 0 {
        return None;
    }
    value_ms.checked_sub(value_ms.rem_euclid(interval_ms))
}

/// Smallest interval boundary at or after `value_ms`, or `None` for a
/// non-positive interval or on overflow.
pub fn align_up_ms(value_ms: i64, interval_ms: i64) -> Option<i64> {
    if interval_ms <= 0 {
        return None;
    }
    let remainder = value_ms.rem_euclid(interval_ms);
    if remainder == 0 {
        Some(value_ms)
    } else {
        value_ms.checked_add(interval_ms - remainder)
    }
}

/// Number of candle open times in `[start_ms, end_ms)` when the first open
/// is at `start_ms` and opens repeat every `interval_ms`. A trailing partial
/// interval still counts as one candle, since its open lies inside the range.
pub fn estimate_candle_count(
    start_ms: i64,
    end_ms: i64,
    interval_ms: i64,
) -> Result<u64, PaginationError> {
    if interval_ms <= 0 {
        return Err(PaginationError::InvalidInterval { interval_ms });
    }
    if end_ms <= start_ms {
        return Err(PaginationError::EmptyOrReversedRange { start_ms, end_ms });
    }
    let span = i128::from(end_ms) - i128::from(start_ms);
    let interval = i128::from(interval_ms);
    let count = (span + interval - 1) / interval;
    u64::try_from(count).map_err(|_| PaginationError::Overflow)
}

/// Number of requests needed for `candle_count` candles at `limit` each.
/// Zero candles need zero requests.
pub fn window_count_for(candle_count: u64, limit: u32) -> Result<u64, PaginationError> {
    if !(MIN_KLINES_LIMIT..=MAX_KLINES_LIMIT).contains(&limit) {
        return Err(PaginationError::InvalidLimit { limit });
    }
    let limit = u64::from(limit);
    Ok(candle_count.div_ceil(limit))
}

/// A request to fetch every candle whose open time lies in a time range.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PaginationRequest {
    /// First candle open time to fetch, in milliseconds.
    pub start_ms: i64,
    /// Exclusive range end in milliseconds; opens at or after it are excluded.
    pub end_ms: i64,
    /// Candle interval in milliseconds (for example [`INTERVAL_15M_MS`]).
    pub interval_ms: i64,
    /// Maximum candles per request, `1..=1000`.
    pub limit: u32,
    /// How the range is snapped to interval boundaries before planning.
    pub alignment: RangeAlignment,
}

impl PaginationRequest {
    /// Builds an exact (unaligned) request.
    pub fn new(start_ms: i64, end_ms: i64, interval_ms: i64, limit: u32) -> Self {
        PaginationRequest {
            start_ms,
            end_ms,
            interval_ms,
            limit,
            alignment: RangeAlignment::Exact,
        }
    }

    /// Builds a 15-minute request, the Step 3 timeframe, aligned to candle
    /// boundaries so no overlapping candle is missed.
    pub fn fifteen_minute(start_ms: i64, end_ms: i64, limit: u32) -> Self {
        PaginationRequest {
            start_ms,
            end_ms,
            interval_ms: INTERVAL_15M_MS,
            limit,
            alignment: RangeAlignment::AlignRange,
        }
    }

    /// Returns a copy with a different alignment mode.
    pub fn with_alignment(mut self, alignment: RangeAlignment) -> Self {
        self.alignment = alignment;
        self
    }

    /// Checks interval, limit, and range ordering without planning.
    pub fn validate(&self) -> Result<(), PaginationError> {
        if self.interval_ms <= 0 {
            return Err(PaginationError::InvalidInterval {
                interval_ms: self.interval_ms,
            });
        }
        if !(MIN_KLINES_LIMIT..=MAX_KLINES_LIMIT).contains(&self.limit) {
            return Err(PaginationError::InvalidLimit { limit: self.limit });
        }
        if self.end_ms <= self.start_ms {
            return Err(PaginationError::EmptyOrReversedRange {
                start_ms: self.start_ms,
                end_ms: self.end_ms,
            });
        }
        Ok(())
    }

    /// The effective half-open range after applying the alignment mode.
    pub fn normalized_range(&self) -> Result<(i64, i64), PaginationError> {
        self.validate()?;
        let start_ms = match self.alignment {
            RangeAlignment::Exact => self.start_ms,
            RangeAlignment::AlignStartDown | RangeAlignment::AlignRange => {
                align_down_ms(self.start_ms, self.interval_ms).ok_or(PaginationError::Overflow)?
            }
        };
        let end_ms = match self.alignment {
            RangeAlignment::Exact | RangeAlignment::AlignStartDown => self.end_ms,
            RangeAlignment::AlignRange => {
                align_up_ms(self.end_ms, self.interval_ms).ok_or(PaginationError::Overflow)?
            }
        };
        if end_ms <= start_ms {
            return Err(PaginationError::EmptyOrReversedRange { start_ms, end_ms });
        }
        Ok((start_ms, end_ms))
    }
}

/// One klines request: a half-open slice of the range holding at most
/// `limit` candle open times.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KlineWindow {
    /// Zero-based position of this window within its plan.
    pub index: usize,
    /// First candle open time in this window, in milliseconds.
    pub start_ms: i64,
    /// Exclusive window end in milliseconds; the next window starts here.
    pub end_ms_exclusive: i64,
    /// The per-request limit this window was planned with.
    pub limit: u32,
    /// Candles expected back if the market traded continuously. The final
    /// window of a plan is usually partial; gaps in trading can also make
    /// any window return fewer.
    pub expected_candles: u64,
}

impl KlineWindow {
    /// Window width in milliseconds, saturating on hand-built extremes.
    pub fn span_ms(&self) -> i64 {
        self.end_ms_exclusive.saturating_sub(self.start_ms)
    }

    /// Value for the endpoint's `startTime` parameter.
    pub fn binance_start_time_ms(&self) -> i64 {
        self.start_ms
    }

    /// Value for the endpoint's inclusive `endTime` parameter: one
    /// millisecond before the exclusive window end, so the next window's
    /// first candle is not requested twice.
    pub fn binance_end_time_inclusive_ms(&self) -> i64 {
        self.end_ms_exclusive.saturating_sub(1)
    }

    /// Whether a candle open time falls inside this window.
    pub fn contains_open_time(&self, open_time_ms: i64) -> bool {
        open_time_ms >= self.start_ms && open_time_ms < self.end_ms_exclusive
    }

    /// Whether this window is expected to return a full `limit` of candles.
    pub fn is_full(&self) -> bool {
        self.expected_candles == u64::from(self.limit)
    }

    /// The expected candle open times in this window, stepping by
    /// `interval_ms` from the window start. Empty for a non-positive
    /// interval; stops early if arithmetic would leave the window.
    pub fn open_times(&self, interval_ms: i64) -> Vec<i64> {
        if interval_ms <= 0 {
            return Vec::new();
        }
        let mut times = Vec::new();
        let mut step = 0_u64;
        while step < self.expected_candles {
            let offset = i128::from(step) * i128::from(interval_ms);
            let open = i128::from(self.start_ms) + offset;
            match i64::try_from(open) {
                Ok(open_ms) if open_ms < self.end_ms_exclusive => times.push(open_ms),
                _ => break,
            }
            step += 1;
        }
        times
    }
}

/// A complete pagination plan: the normalized range and its ordered windows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PaginationPlan {
    /// The request this plan was built from.
    pub request: PaginationRequest,
    /// Normalized range start (after alignment), in milliseconds.
    pub start_ms: i64,
    /// Normalized exclusive range end (after alignment), in milliseconds.
    pub end_ms: i64,
    /// Total candles expected across all windows.
    pub total_expected_candles: u64,
    /// Windows in request order; they tile `[start_ms, end_ms)` exactly.
    pub windows: Vec<KlineWindow>,
}

impl PaginationPlan {
    /// Number of windows (and therefore requests) in the plan.
    pub fn len(&self) -> usize {
        self.windows.len()
    }

    /// Whether the plan has no windows. Plans from [`plan_windows`] always
    /// have at least one; this exists for hand-built plans.
    pub fn is_empty(&self) -> bool {
        self.windows.is_empty()
    }

    /// The first window, if any.
    pub fn first(&self) -> Option<&KlineWindow> {
        self.windows.first()
    }

    /// The last window, if any.
    pub fn last(&self) -> Option<&KlineWindow> {
        self.windows.last()
    }

    /// The window at `index`, if it exists.
    pub fn window(&self, index: usize) -> Option<&KlineWindow> {
        self.windows.get(index)
    }

    /// Sum of per-window limits: the most candles the plan could return.
    pub fn total_limit_capacity(&self) -> u64 {
        self.windows.iter().fold(0_u64, |acc, window| {
            acc.saturating_add(u64::from(window.limit))
        })
    }

    /// Capacity left unused because the final window is partial.
    pub fn unused_capacity(&self) -> u64 {
        self.total_limit_capacity()
            .saturating_sub(self.total_expected_candles)
    }
}

/// Splits a request's range into windows of at most `limit` candles each.
///
/// Every window except possibly the last is full. Fails on an invalid
/// interval, limit, or range, and when the range would need more than
/// [`MAX_PLANNED_WINDOWS`] requests.
pub fn plan_windows(request: PaginationRequest) -> Result<PaginationPlan, PaginationError> {
    let (start_ms, end_ms) = request.normalized_range()?;
    let total_expected_candles = estimate_candle_count(start_ms, end_ms, request.interval_ms)?;
    let windows_needed = window_count_for(total_expected_candles, request.limit)?;
    if windows_needed > MAX_PLANNED_WINDOWS as u64 {
        return Err(PaginationError::TooManyWindows {
            requested_windows: windows_needed,
            max_windows: MAX_PLANNED_WINDOWS,
        });
    }

    let interval = i128::from(request.interval_ms);
    let limit = u64::from(request.limit);
    let mut windows = Vec::new();
    let mut remaining = total_expected_candles;
    for index in 0..windows_needed {
        let expected_candles = remaining.min(limit);
        let window_start = i128::from(start_ms) + i128::from(index) * i128::from(limit) * interval;
        let window_end =
            (window_start + i128::from(expected_candles) * interval).min(i128::from(end_ms));
        windows.push(KlineWindow {
            index: usize::try_from(index).map_err(|_| PaginationError::Overflow)?,
            start_ms: i64::try_from(window_start).map_err(|_| PaginationError::Overflow)?,
            end_ms_exclusive: i64::try_from(window_end).map_err(|_| PaginationError::Overflow)?,
            limit: request.limit,
            expected_candles,
        });
        remaining -= expected_candles;
    }

    Ok(PaginationPlan {
        request,
        start_ms,
        end_ms,
        total_expected_candles,
        windows,
    })
}

/// Plans fetching the most recent `candle_count` candles ending at
/// `end_ms_exclusive` (typically the current candle boundary), oldest first.
pub fn plan_last_n(
    end_ms_exclusive: i64,
    candle_count: u64,
    interval_ms: i64,
    limit: u32,
) -> Result<PaginationPlan, PaginationError> {
    if candle_count == 0 {
        return Err(PaginationError::InvalidCandleCount {
            count: candle_count,
        });
    }
    if interval_ms <= 0 {
        return Err(PaginationError::InvalidInterval { interval_ms });
    }
    let span = i128::from(candle_count) * i128::from(interval_ms);
    let start = i128::from(end_ms_exclusive) - span;
    let start_ms = i64::try_from(start).map_err(|_| PaginationError::Overflow)?;
    plan_windows(PaginationRequest::new(
        start_ms,
        end_ms_exclusive,
        interval_ms,
        limit,
    ))
}

/// [`plan_last_n`] for the 15-minute timeframe.
pub fn plan_last_n_15m(
    end_ms_exclusive: i64,
    candle_count: u64,
    limit: u32,
) -> Result<PaginationPlan, PaginationError> {
    plan_last_n(end_ms_exclusive, candle_count, INTERVAL_15M_MS, limit)
}

/// Whether two windows share any millisecond.
pub fn windows_overlap(a: &KlineWindow, b: &KlineWindow) -> bool {
    a.start_ms < b.end_ms_exclusive && b.start_ms < a.end_ms_exclusive
}

/// Whether windows tile contiguously: each starts where the previous ended,
/// with no gap and no overlap. Empty and single-window slices are contiguous.
pub fn windows_are_contiguous(windows: &[KlineWindow]) -> bool {
    windows
        .windows(2)
        .all(|pair| pair[0].end_ms_exclusive == pair[1].start_ms)
}

/// The next candle open time after `last_open_ms`, for resuming a fetch
/// without re-requesting the candle already received. `None` for a
/// non-positive interval or on overflow.
pub fn next_start_after(last_open_ms: i64, interval_ms: i64) -> Option<i64> {
    if interval_ms <= 0 {
        return None;
    }
    last_open_ms.checked_add(interval_ms)
}

/// Stateful walker over the windows of a range, for fetch loops that request
/// one window, process it, then ask for the next. Unlike a prebuilt
/// [`PaginationPlan`], a cursor can be nudged forward past whatever a batch
/// actually returned, which handles trading gaps and short responses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PaginationCursor {
    /// Start of the next window to request, in milliseconds.
    pub next_start_ms: i64,
    /// Exclusive end of the whole range, in milliseconds.
    pub end_ms: i64,
    /// Candle interval in milliseconds.
    pub interval_ms: i64,
    /// Maximum candles per request, `1..=1000`.
    pub limit: u32,
    /// Index the next window will carry.
    pub next_index: usize,
}

impl PaginationCursor {
    /// Builds a cursor from a request, honoring its alignment mode.
    pub fn from_request(request: PaginationRequest) -> Result<Self, PaginationError> {
        let (start_ms, end_ms) = request.normalized_range()?;
        Ok(PaginationCursor {
            next_start_ms: start_ms,
            end_ms,
            interval_ms: request.interval_ms,
            limit: request.limit,
            next_index: 0,
        })
    }

    /// Builds an exact-range cursor without alignment.
    pub fn from_range(
        start_ms: i64,
        end_ms: i64,
        interval_ms: i64,
        limit: u32,
    ) -> Result<Self, PaginationError> {
        PaginationCursor::from_request(PaginationRequest::new(start_ms, end_ms, interval_ms, limit))
    }

    /// Whether every window in the range has been handed out.
    pub fn is_exhausted(&self) -> bool {
        self.next_start_ms >= self.end_ms
    }

    /// Candles still to fetch, assuming continuous trading. Zero when the
    /// cursor is exhausted or was hand-built with invalid fields.
    pub fn remaining_candles(&self) -> u64 {
        if self.is_exhausted() {
            return 0;
        }
        estimate_candle_count(self.next_start_ms, self.end_ms, self.interval_ms).unwrap_or(0)
    }

    /// Requests still needed at the cursor's limit.
    pub fn remaining_windows(&self) -> u64 {
        window_count_for(self.remaining_candles(), self.limit).unwrap_or(0)
    }

    /// The next window without advancing the cursor.
    pub fn peek_window(&self) -> Option<KlineWindow> {
        if self.is_exhausted()
            || self.interval_ms <= 0
            || !(MIN_KLINES_LIMIT..=MAX_KLINES_LIMIT).contains(&self.limit)
        {
            return None;
        }
        let expected_candles = self.remaining_candles().min(u64::from(self.limit));
        if expected_candles == 0 {
            return None;
        }
        let end = (i128::from(self.next_start_ms)
            + i128::from(expected_candles) * i128::from(self.interval_ms))
        .min(i128::from(self.end_ms));
        Some(KlineWindow {
            index: self.next_index,
            start_ms: self.next_start_ms,
            end_ms_exclusive: i64::try_from(end).ok()?,
            limit: self.limit,
            expected_candles,
        })
    }

    /// Hands out the next window and advances past it, or `None` when done.
    pub fn next_window(&mut self) -> Option<KlineWindow> {
        let window = self.peek_window()?;
        self.next_start_ms = window.end_ms_exclusive;
        self.next_index = self.next_index.saturating_add(1);
        Some(window)
    }

    /// Moves the cursor to just after a candle that was actually received,
    /// for resuming after a short or gappy batch. Never moves backwards.
    /// Returns whether the cursor advanced.
    pub fn advance_past_open_time(&mut self, last_open_ms: i64) -> bool {
        let Some(next) = next_start_after(last_open_ms, self.interval_ms) else {
            return false;
        };
        let target = next.min(self.end_ms);
        if target > self.next_start_ms {
            self.next_start_ms = target;
            true
        } else {
            false
        }
    }

    /// Rewinds the cursor to `start_ms` and resets the window index.
    pub fn reset(&mut self, start_ms: i64) {
        self.next_start_ms = start_ms;
        self.next_index = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const M15: i64 = INTERVAL_15M_MS;

    #[test]
    fn exact_multiple_splits_into_full_windows() {
        let plan =
            plan_windows(PaginationRequest::new(0, 2_000 * M15, M15, 1000)).expect("valid request");
        assert_eq!(plan.len(), 2);
        assert!(!plan.is_empty());
        assert_eq!(plan.total_expected_candles, 2_000);
        assert_eq!(plan.unused_capacity(), 0);
        assert!(plan.windows.iter().all(|window| window.is_full()));
        assert!(windows_are_contiguous(&plan.windows));
        let first = plan.first().expect("first window");
        assert_eq!(first.binance_start_time_ms(), 0);
        assert_eq!(first.binance_end_time_inclusive_ms(), 1_000 * M15 - 1);
        let second = plan.window(1).expect("second window");
        assert_eq!(second.start_ms, 1_000 * M15);
        assert!(!windows_overlap(first, second));
        assert!(plan.window(2).is_none());
    }

    #[test]
    fn partial_final_window_carries_the_remainder() {
        let plan =
            plan_windows(PaginationRequest::new(0, 2_500 * M15, M15, 1000)).expect("valid request");
        assert_eq!(plan.len(), 3);
        let last = plan.last().expect("last window");
        assert_eq!(last.index, 2);
        assert_eq!(last.expected_candles, 500);
        assert!(!last.is_full());
        assert_eq!(plan.total_limit_capacity(), 3_000);
        assert_eq!(plan.unused_capacity(), 500);
        assert!(windows_are_contiguous(&plan.windows));
    }

    #[test]
    fn trailing_partial_interval_counts_as_a_candle() {
        // Ten full intervals plus one millisecond: the eleventh candle's
        // open time is inside the range.
        let end_ms = 10 * M15 + 1;
        assert_eq!(estimate_candle_count(0, end_ms, M15), Ok(11));
        let plan =
            plan_windows(PaginationRequest::new(0, end_ms, M15, 1000)).expect("valid request");
        assert_eq!(plan.len(), 1);
        assert_eq!(plan.total_expected_candles, 11);
        assert_eq!(plan.windows[0].end_ms_exclusive, end_ms);
        assert_eq!(plan.windows[0].span_ms(), end_ms);
        assert!(plan.windows[0].contains_open_time(10 * M15));
        assert!(!plan.windows[0].contains_open_time(end_ms));
    }

    #[test]
    fn alignment_snaps_range_to_candle_boundaries() {
        let request = PaginationRequest::fifteen_minute(M15 + 123, 3 * M15 + 456, 1000);
        let plan = plan_windows(request).expect("valid request");
        assert_eq!(plan.start_ms, M15);
        assert_eq!(plan.end_ms, 4 * M15);
        assert_eq!(plan.total_expected_candles, 3);

        let start_only = PaginationRequest::new(M15 + 123, 3 * M15, M15, 1000)
            .with_alignment(RangeAlignment::AlignStartDown);
        assert_eq!(start_only.normalized_range(), Ok((M15, 3 * M15)));
    }

    #[test]
    fn invalid_requests_are_rejected_not_panicked_on() {
        assert_eq!(
            plan_windows(PaginationRequest::new(0, M15, 0, 1000)),
            Err(PaginationError::InvalidInterval { interval_ms: 0 })
        );
        assert_eq!(
            plan_windows(PaginationRequest::new(0, M15, M15, 0)),
            Err(PaginationError::InvalidLimit { limit: 0 })
        );
        assert_eq!(
            plan_windows(PaginationRequest::new(0, M15, M15, 1001)),
            Err(PaginationError::InvalidLimit { limit: 1001 })
        );
        assert_eq!(
            plan_windows(PaginationRequest::new(M15, M15, M15, 1000)),
            Err(PaginationError::EmptyOrReversedRange {
                start_ms: M15,
                end_ms: M15,
            })
        );
        assert_eq!(
            estimate_candle_count(5, 5, M15),
            Err(PaginationError::EmptyOrReversedRange {
                start_ms: 5,
                end_ms: 5,
            })
        );
        assert_eq!(window_count_for(0, 1000), Ok(0));
        assert_eq!(window_count_for(1, 1000), Ok(1));
    }

    #[test]
    fn oversized_range_hits_the_window_cap() {
        let result = plan_windows(PaginationRequest::new(0, 200_000, 1, 1));
        assert_eq!(
            result,
            Err(PaginationError::TooManyWindows {
                requested_windows: 200_000,
                max_windows: MAX_PLANNED_WINDOWS,
            })
        );
    }

    #[test]
    fn cursor_walks_the_same_windows_as_the_plan() {
        let request = PaginationRequest::new(0, 2_500 * M15, M15, 1000);
        let plan = plan_windows(request).expect("valid request");
        let mut cursor = PaginationCursor::from_request(request).expect("valid cursor");
        assert_eq!(cursor.remaining_candles(), 2_500);
        assert_eq!(cursor.remaining_windows(), 3);

        // Peeking does not advance.
        assert_eq!(cursor.peek_window(), cursor.peek_window());
        assert_eq!(cursor.next_index, 0);

        let mut walked = Vec::new();
        while let Some(window) = cursor.next_window() {
            walked.push(window);
        }
        assert_eq!(walked, plan.windows);
        assert!(cursor.is_exhausted());
        assert_eq!(cursor.remaining_candles(), 0);
        assert_eq!(cursor.next_window(), None);

        cursor.reset(0);
        assert!(!cursor.is_exhausted());
        assert_eq!(cursor.peek_window().map(|window| window.index), Some(0));
    }

    #[test]
    fn cursor_resumes_after_last_received_candle() {
        let mut cursor =
            PaginationCursor::from_range(0, 100 * M15, M15, 1000).expect("valid cursor");
        // A batch returned candles up to open time 41 intervals in.
        assert!(cursor.advance_past_open_time(41 * M15));
        assert_eq!(cursor.next_start_ms, 42 * M15);
        assert_eq!(cursor.remaining_candles(), 58);
        // Stale progress reports never move the cursor backwards.
        assert!(!cursor.advance_past_open_time(10 * M15));
        assert_eq!(cursor.next_start_ms, 42 * M15);
        // Advancing past the end exhausts the cursor.
        assert!(cursor.advance_past_open_time(500 * M15));
        assert!(cursor.is_exhausted());
        assert_eq!(next_start_after(41 * M15, M15), Some(42 * M15));
        assert_eq!(next_start_after(0, 0), None);
        assert_eq!(next_start_after(i64::MAX, M15), None);
    }

    #[test]
    fn plan_last_n_counts_backwards_from_the_end() {
        let end_ms = 3_000 * M15;
        let plan = plan_last_n_15m(end_ms, 2_500, 1000).expect("valid plan");
        assert_eq!(plan.start_ms, 500 * M15);
        assert_eq!(plan.end_ms, end_ms);
        assert_eq!(plan.len(), 3);
        assert_eq!(plan.total_expected_candles, 2_500);
        assert_eq!(
            plan_last_n_15m(end_ms, 0, 1000),
            Err(PaginationError::InvalidCandleCount { count: 0 })
        );
        assert_eq!(
            plan_last_n(i64::MIN + M15, 10, M15, 1000),
            Err(PaginationError::Overflow)
        );
    }

    #[test]
    fn limit_normalization_and_alignment_helpers() {
        assert_eq!(normalize_limit(0), MIN_KLINES_LIMIT);
        assert_eq!(normalize_limit(250), 250);
        assert_eq!(normalize_limit(5_000), MAX_KLINES_LIMIT);
        assert_eq!(align_down_ms(M15 + 1, M15), Some(M15));
        assert_eq!(align_down_ms(-1, M15), Some(-M15));
        assert_eq!(align_up_ms(M15 + 1, M15), Some(2 * M15));
        assert_eq!(align_up_ms(-1, M15), Some(0));
        assert_eq!(align_up_ms(2 * M15, M15), Some(2 * M15));
        assert_eq!(align_down_ms(0, 0), None);
        assert_eq!(align_up_ms(i64::MAX, M15), None);
    }

    #[test]
    fn window_open_times_step_by_interval() {
        let plan =
            plan_windows(PaginationRequest::new(0, 4 * M15, M15, 1000)).expect("valid request");
        let window = plan.first().expect("window");
        assert_eq!(window.open_times(M15), vec![0, M15, 2 * M15, 3 * M15]);
        assert!(window.open_times(0).is_empty());
        assert!(windows_are_contiguous(&[]));
        assert!(windows_are_contiguous(&plan.windows));
    }
}
