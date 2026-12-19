//! Maximum-trades-per-UTC-day tracking from caller-supplied timestamps.
//!
//! Overtrading is a risk in its own right: every extra entry pays fees and
//! slippage and gives a strategy more chances to compound a bad day. This
//! module caps how many trades may be opened inside one UTC calendar day.
//! It is pure, deterministic logic: the caller supplies each trade time as
//! Unix epoch milliseconds, and the tracker answers whether one more trade
//! is allowed. It reads no clock, performs no I/O, and places no orders.
//!
//! Days are UTC days, so the count resets exactly at 00:00:00.000 UTC
//! regardless of the operator's local timezone. A timestamp from an earlier
//! UTC day than the day already being tracked is rejected as stale rather
//! than resetting the counter backwards, which would let alternating
//! timestamps bypass the limit. Pure helpers also analyse a slice of
//! historical timestamps (for example a backtest's trade times) without
//! building a tracker.

/// Milliseconds in one second.
pub const MILLIS_PER_SECOND: i64 = 1_000;

/// Seconds in one UTC day.
pub const SECONDS_PER_UTC_DAY: i64 = 86_400;

/// Milliseconds in one UTC day.
pub const MILLIS_PER_UTC_DAY: i64 = 86_400_000;

/// Limit used by [`MaxTradesPerDayTracker::default`].
pub const DEFAULT_MAX_TRADES_PER_DAY: u32 = 10;

/// Index of the UTC day containing `timestamp_ms`.
///
/// Day `0` is 1970-01-01 UTC. Euclidean division keeps pre-epoch
/// timestamps correct: `-1` millisecond belongs to day `-1`, not day `0`.
pub fn utc_day_index_from_millis(timestamp_ms: i64) -> i64 {
    timestamp_ms.div_euclid(MILLIS_PER_UTC_DAY)
}

/// Index of the UTC day containing `timestamp_secs` (Unix epoch seconds).
pub fn utc_day_index_from_seconds(timestamp_secs: i64) -> i64 {
    timestamp_secs.div_euclid(SECONDS_PER_UTC_DAY)
}

/// First millisecond of UTC day `day_index`, saturating at the `i64` range.
pub fn utc_day_start_millis(day_index: i64) -> i64 {
    day_index.saturating_mul(MILLIS_PER_UTC_DAY)
}

/// First millisecond of the day after UTC day `day_index` (exclusive end),
/// saturating at the `i64` range.
pub fn utc_day_end_millis_exclusive(day_index: i64) -> i64 {
    day_index
        .saturating_add(1)
        .saturating_mul(MILLIS_PER_UTC_DAY)
}

/// Milliseconds elapsed since the start of the UTC day containing
/// `timestamp_ms`, always in `0..MILLIS_PER_UTC_DAY`.
pub fn millis_since_utc_day_start(timestamp_ms: i64) -> i64 {
    timestamp_ms.rem_euclid(MILLIS_PER_UTC_DAY)
}

/// Milliseconds from `timestamp_ms` until the next UTC midnight, always in
/// `1..=MILLIS_PER_UTC_DAY`. At exactly midnight a full day remains.
pub fn millis_until_next_utc_day(timestamp_ms: i64) -> i64 {
    MILLIS_PER_UTC_DAY - millis_since_utc_day_start(timestamp_ms)
}

/// Sorted UTC day indices for `timestamps_ms`, one entry per timestamp.
///
/// Duplicates are kept, so runs of equal values are the per-day counts.
/// Sorting makes the history helpers below independent of input order.
pub fn sorted_utc_day_indices(timestamps_ms: &[i64]) -> Vec<i64> {
    let mut days: Vec<i64> = timestamps_ms
        .iter()
        .map(|timestamp_ms| utc_day_index_from_millis(*timestamp_ms))
        .collect();
    days.sort_unstable();
    days
}

/// How many of `timestamps_ms` fall on UTC day `day_index`.
pub fn count_trades_on_utc_day(timestamps_ms: &[i64], day_index: i64) -> u32 {
    let count = timestamps_ms
        .iter()
        .filter(|timestamp_ms| utc_day_index_from_millis(**timestamp_ms) == day_index)
        .count();
    u32::try_from(count).unwrap_or(u32::MAX)
}

/// How many of `timestamps_ms` fall on the same UTC day as `reference_ms`.
pub fn count_trades_on_same_utc_day(timestamps_ms: &[i64], reference_ms: i64) -> u32 {
    count_trades_on_utc_day(timestamps_ms, utc_day_index_from_millis(reference_ms))
}

/// Largest number of timestamps sharing one UTC day; `0` for empty input.
pub fn busiest_utc_day_count(timestamps_ms: &[i64]) -> u32 {
    let mut current_day: Option<i64> = None;
    let mut run: u32 = 0;
    let mut busiest: u32 = 0;
    for day_index in sorted_utc_day_indices(timestamps_ms) {
        if current_day == Some(day_index) {
            run = run.saturating_add(1);
        } else {
            current_day = Some(day_index);
            run = 1;
        }
        busiest = busiest.max(run);
    }
    busiest
}

/// How many distinct UTC days appear in `timestamps_ms`.
pub fn distinct_utc_day_count(timestamps_ms: &[i64]) -> u32 {
    let mut previous_day: Option<i64> = None;
    let mut distinct: u32 = 0;
    for day_index in sorted_utc_day_indices(timestamps_ms) {
        if previous_day != Some(day_index) {
            distinct = distinct.saturating_add(1);
            previous_day = Some(day_index);
        }
    }
    distinct
}

/// Earliest UTC day whose trade count exceeds `max_trades_per_day`.
///
/// Returns `None` when every day is within the limit (including for empty
/// input). With a limit of `0`, the first day present is already over it.
pub fn first_utc_day_over_limit(timestamps_ms: &[i64], max_trades_per_day: u32) -> Option<i64> {
    let mut current_day: Option<i64> = None;
    let mut run: u32 = 0;
    for day_index in sorted_utc_day_indices(timestamps_ms) {
        if current_day == Some(day_index) {
            run = run.saturating_add(1);
        } else {
            current_day = Some(day_index);
            run = 1;
        }
        if run > max_trades_per_day {
            return Some(day_index);
        }
    }
    None
}

/// Whether any UTC day in `timestamps_ms` exceeds `max_trades_per_day`.
pub fn exceeds_limit_on_any_utc_day(timestamps_ms: &[i64], max_trades_per_day: u32) -> bool {
    first_utc_day_over_limit(timestamps_ms, max_trades_per_day).is_some()
}

/// Trades still allowed on the UTC day containing `reference_ms`, given the
/// trades already present in `timestamps_ms` and the daily limit.
pub fn remaining_trades_on_utc_day(
    max_trades_per_day: u32,
    timestamps_ms: &[i64],
    reference_ms: i64,
) -> u32 {
    let used = count_trades_on_same_utc_day(timestamps_ms, reference_ms);
    max_trades_per_day.saturating_sub(used)
}

/// Whether a trade at a given timestamp may be opened, and if not, why.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TradeAdmission {
    /// The trade is within the daily limit and was (or would be) counted.
    Allowed,
    /// The UTC day's trade limit has already been reached.
    DailyLimitReached,
    /// The timestamp belongs to an earlier UTC day than the one being
    /// tracked, so counting it would rewind the daily counter.
    StaleTimestamp,
}

impl TradeAdmission {
    /// Whether the trade may proceed.
    pub fn is_allowed(&self) -> bool {
        *self == Self::Allowed
    }

    /// Whether the trade was refused.
    pub fn is_rejected(&self) -> bool {
        !self.is_allowed()
    }
}

/// The result of checking or recording one trade against the daily limit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TradeAdmissionOutcome {
    /// Whether the trade was allowed, and if not, why.
    pub admission: TradeAdmission,
    /// UTC day index of the timestamp that was checked.
    pub day_index: i64,
    /// Trades counted on the tracker's current UTC day after the attempt.
    /// For a stale timestamp this is the (later) current day's count.
    pub trades_today: u32,
    /// Further trades allowed at that timestamp after the attempt. This is
    /// `0` for a stale timestamp, which can never be admitted.
    pub remaining_today: u32,
    /// Daily limit in effect for the attempt.
    pub max_trades_per_day: u32,
}

impl TradeAdmissionOutcome {
    /// Whether the trade may proceed.
    pub fn is_allowed(&self) -> bool {
        self.admission.is_allowed()
    }

    /// Whether the trade was refused.
    pub fn is_rejected(&self) -> bool {
        self.admission.is_rejected()
    }
}

/// Stateful cap on trades opened per UTC calendar day.
///
/// Gate each new entry on [`MaxTradesPerDayTracker::try_record_trade`]
/// (which counts the trade when it admits it) or preview with
/// [`MaxTradesPerDayTracker::decision_at`]. The counter rolls over
/// automatically when a timestamp from a later UTC day arrives. A limit of
/// `0` blocks every trade. Timestamps within the current day may arrive in
/// any order; timestamps from earlier days are rejected as stale.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MaxTradesPerDayTracker {
    /// Maximum trades allowed per UTC day; `0` blocks all trading.
    pub max_trades_per_day: u32,
    /// UTC day index currently being counted, if any trade or rollover has
    /// been seen yet.
    pub current_day_index: Option<i64>,
    /// Trades counted on `current_day_index`.
    pub trades_today: u32,
    /// Total trades admitted over the tracker's lifetime.
    pub total_recorded_trades: u64,
    /// Total trades refused, for any reason.
    pub rejected_trades: u64,
    /// Trades refused specifically because their timestamp was stale.
    pub stale_rejected_trades: u64,
    /// Highest admitted trade count reached on any single UTC day.
    pub peak_trades_in_day: u32,
    /// UTC days on which at least one trade was admitted.
    pub days_with_trades: u64,
    /// Latest timestamp of an admitted trade, if any.
    pub last_recorded_timestamp_ms: Option<i64>,
}

impl Default for MaxTradesPerDayTracker {
    fn default() -> Self {
        Self::new(DEFAULT_MAX_TRADES_PER_DAY)
    }
}

impl MaxTradesPerDayTracker {
    /// Creates a tracker allowing `max_trades_per_day` trades per UTC day.
    pub fn new(max_trades_per_day: u32) -> Self {
        Self {
            max_trades_per_day,
            current_day_index: None,
            trades_today: 0,
            total_recorded_trades: 0,
            rejected_trades: 0,
            stale_rejected_trades: 0,
            peak_trades_in_day: 0,
            days_with_trades: 0,
            last_recorded_timestamp_ms: None,
        }
    }

    /// Builds a tracker by replaying historical trade timestamps.
    ///
    /// Timestamps are replayed in chronological order regardless of input
    /// order, so trades beyond the limit on any day land in
    /// `rejected_trades` and the tracker ends on the latest day present,
    /// ready to gate the next live trade.
    pub fn from_timestamps(max_trades_per_day: u32, timestamps_ms: &[i64]) -> Self {
        let mut sorted: Vec<i64> = timestamps_ms.to_vec();
        sorted.sort_unstable();
        let mut tracker = Self::new(max_trades_per_day);
        for timestamp_ms in sorted {
            tracker.try_record_trade(timestamp_ms);
        }
        tracker
    }

    /// Changes the daily limit, returning the previous limit.
    ///
    /// Lowering the limit below today's count blocks further trades today
    /// (the count itself is kept); raising it re-opens the day immediately.
    pub fn set_max_trades_per_day(&mut self, max_trades_per_day: u32) -> u32 {
        let previous = self.max_trades_per_day;
        self.max_trades_per_day = max_trades_per_day;
        previous
    }

    /// Trades counted on UTC day `day_index`. Only the current day is
    /// retained, so other days report `0`; use the slice helpers above to
    /// analyse full history.
    pub fn trades_on_day_index(&self, day_index: i64) -> u32 {
        if self.current_day_index == Some(day_index) {
            self.trades_today
        } else {
            0
        }
    }

    /// Trades counted on the UTC day containing `timestamp_ms`.
    pub fn trades_at(&self, timestamp_ms: i64) -> u32 {
        self.trades_on_day_index(utc_day_index_from_millis(timestamp_ms))
    }

    /// Further trades allowed at `timestamp_ms` without recording one.
    ///
    /// A future UTC day starts with the full limit, the current day has
    /// whatever is left, and a stale (earlier-day) timestamp has none.
    pub fn remaining_at(&self, timestamp_ms: i64) -> u32 {
        let day_index = utc_day_index_from_millis(timestamp_ms);
        match self.current_day_index {
            Some(current_day) if day_index < current_day => 0,
            Some(current_day) if day_index == current_day => {
                self.max_trades_per_day.saturating_sub(self.trades_today)
            }
            _ => self.max_trades_per_day,
        }
    }

    /// Further trades allowed on the current tracked day; the full limit
    /// when no day has been seen yet.
    pub fn remaining_today(&self) -> u32 {
        self.max_trades_per_day.saturating_sub(self.trades_today)
    }

    /// Whether one more trade may be opened at `timestamp_ms`.
    pub fn can_trade_at(&self, timestamp_ms: i64) -> bool {
        self.remaining_at(timestamp_ms) > 0
    }

    /// Whether no further trade may be opened at `timestamp_ms`, whether
    /// because the limit is reached, the limit is `0`, or the timestamp is
    /// stale.
    pub fn is_exhausted_at(&self, timestamp_ms: i64) -> bool {
        self.remaining_at(timestamp_ms) == 0
    }

    /// Fraction of the daily limit used at `timestamp_ms`.
    ///
    /// This exceeds `1.0` only if the limit was lowered below today's
    /// count. A limit of `0` reports `1.0`: there is no capacity at all.
    pub fn utilization_at(&self, timestamp_ms: i64) -> f64 {
        if self.max_trades_per_day == 0 {
            return 1.0;
        }
        f64::from(self.trades_at(timestamp_ms)) / f64::from(self.max_trades_per_day)
    }

    /// Fraction of the daily limit used on the current tracked day.
    pub fn utilization_today(&self) -> f64 {
        if self.max_trades_per_day == 0 {
            return 1.0;
        }
        f64::from(self.trades_today) / f64::from(self.max_trades_per_day)
    }

    /// Previews the admission decision for `timestamp_ms` without counting
    /// the trade or advancing the tracked day.
    pub fn decision_at(&self, timestamp_ms: i64) -> TradeAdmissionOutcome {
        let day_index = utc_day_index_from_millis(timestamp_ms);
        let admission = match self.current_day_index {
            Some(current_day) if day_index < current_day => TradeAdmission::StaleTimestamp,
            _ if self.remaining_at(timestamp_ms) == 0 => TradeAdmission::DailyLimitReached,
            _ => TradeAdmission::Allowed,
        };
        TradeAdmissionOutcome {
            admission,
            day_index,
            trades_today: self.trades_at(timestamp_ms),
            remaining_today: self.remaining_at(timestamp_ms),
            max_trades_per_day: self.max_trades_per_day,
        }
    }

    /// Admits and counts a trade at `timestamp_ms`, or refuses it.
    ///
    /// A timestamp from a later UTC day first rolls the counter over to
    /// that day. A refused trade never increments today's count; it is
    /// tallied in `rejected_trades` (and `stale_rejected_trades` when the
    /// timestamp predates the tracked day).
    pub fn try_record_trade(&mut self, timestamp_ms: i64) -> TradeAdmissionOutcome {
        let day_index = utc_day_index_from_millis(timestamp_ms);
        if let Some(current_day) = self.current_day_index {
            if day_index < current_day {
                self.rejected_trades = self.rejected_trades.saturating_add(1);
                self.stale_rejected_trades = self.stale_rejected_trades.saturating_add(1);
                return TradeAdmissionOutcome {
                    admission: TradeAdmission::StaleTimestamp,
                    day_index,
                    trades_today: self.trades_today,
                    remaining_today: 0,
                    max_trades_per_day: self.max_trades_per_day,
                };
            }
        }
        if self.current_day_index != Some(day_index) {
            self.current_day_index = Some(day_index);
            self.trades_today = 0;
        }
        if self.trades_today >= self.max_trades_per_day {
            self.rejected_trades = self.rejected_trades.saturating_add(1);
            return TradeAdmissionOutcome {
                admission: TradeAdmission::DailyLimitReached,
                day_index,
                trades_today: self.trades_today,
                remaining_today: 0,
                max_trades_per_day: self.max_trades_per_day,
            };
        }
        self.trades_today = self.trades_today.saturating_add(1);
        self.total_recorded_trades = self.total_recorded_trades.saturating_add(1);
        self.peak_trades_in_day = self.peak_trades_in_day.max(self.trades_today);
        if self.trades_today == 1 {
            self.days_with_trades = self.days_with_trades.saturating_add(1);
        }
        self.last_recorded_timestamp_ms = Some(match self.last_recorded_timestamp_ms {
            Some(previous) if previous > timestamp_ms => previous,
            _ => timestamp_ms,
        });
        TradeAdmissionOutcome {
            admission: TradeAdmission::Allowed,
            day_index,
            trades_today: self.trades_today,
            remaining_today: self.remaining_today(),
            max_trades_per_day: self.max_trades_per_day,
        }
    }

    /// Advances the tracked day to the UTC day containing `timestamp_ms`,
    /// clearing today's count. Returns `true` if the day changed.
    ///
    /// Timestamps on the current or an earlier day change nothing, so a
    /// timer tick can call this safely at any moment.
    pub fn roll_over_to(&mut self, timestamp_ms: i64) -> bool {
        let day_index = utc_day_index_from_millis(timestamp_ms);
        match self.current_day_index {
            Some(current_day) if day_index <= current_day => false,
            _ => {
                self.current_day_index = Some(day_index);
                self.trades_today = 0;
                true
            }
        }
    }

    /// Timestamp at which the current tracked day ends and the count
    /// resets, if a day is being tracked.
    pub fn next_reset_timestamp_ms(&self) -> Option<i64> {
        self.current_day_index.map(utc_day_end_millis_exclusive)
    }

    /// Milliseconds from `timestamp_ms` until the daily count resets.
    ///
    /// When `timestamp_ms` is already past the tracked day, the reset has
    /// effectively happened, so this measures to the following midnight.
    pub fn millis_until_reset_at(&self, timestamp_ms: i64) -> i64 {
        let day_index = utc_day_index_from_millis(timestamp_ms);
        match self.current_day_index {
            Some(current_day) if day_index <= current_day => {
                utc_day_end_millis_exclusive(current_day).saturating_sub(timestamp_ms)
            }
            _ => millis_until_next_utc_day(timestamp_ms),
        }
    }

    /// Clears today's count while staying on the current day, an explicit
    /// operator override that re-opens the full daily limit.
    pub fn reset_today_count(&mut self) {
        self.trades_today = 0;
    }

    /// Clears every counter and the tracked day, keeping only the limit.
    pub fn reset_all(&mut self) {
        *self = Self::new(self.max_trades_per_day);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: i64 = MILLIS_PER_UTC_DAY;

    #[test]
    fn utc_day_boundaries_include_pre_epoch() {
        assert_eq!(utc_day_index_from_millis(0), 0);
        assert_eq!(utc_day_index_from_millis(DAY - 1), 0);
        assert_eq!(utc_day_index_from_millis(DAY), 1);
        assert_eq!(utc_day_index_from_millis(-1), -1);
        assert_eq!(utc_day_index_from_millis(-DAY), -1);
        assert_eq!(utc_day_index_from_millis(-DAY - 1), -2);
        assert_eq!(utc_day_index_from_seconds(86_399), 0);
        assert_eq!(utc_day_index_from_seconds(86_400), 1);
        assert_eq!(utc_day_index_from_seconds(-1), -1);
        assert_eq!(utc_day_start_millis(3), 3 * DAY);
        assert_eq!(utc_day_end_millis_exclusive(3), 4 * DAY);
        assert_eq!(millis_since_utc_day_start(DAY + 5), 5);
        assert_eq!(millis_since_utc_day_start(-1), DAY - 1);
        assert_eq!(millis_until_next_utc_day(0), DAY);
        assert_eq!(millis_until_next_utc_day(DAY - 1), 1);
        assert_eq!(millis_until_next_utc_day(-1), 1);
    }

    #[test]
    fn allows_up_to_limit_then_rejects() {
        let mut tracker = MaxTradesPerDayTracker::new(3);
        assert!(tracker.can_trade_at(1_000));
        assert_eq!(tracker.remaining_at(1_000), 3);
        // A preview must not consume capacity.
        let preview = tracker.decision_at(1_000);
        assert!(preview.is_allowed());
        assert_eq!(tracker.trades_today, 0);
        assert_eq!(tracker.current_day_index, None);

        let first = tracker.try_record_trade(1_000);
        assert!(first.is_allowed());
        assert_eq!(first.trades_today, 1);
        assert_eq!(first.remaining_today, 2);
        assert!(tracker.try_record_trade(2_000).is_allowed());
        assert!(tracker.try_record_trade(3_000).is_allowed());
        assert_eq!(tracker.remaining_today(), 0);
        assert!(tracker.is_exhausted_at(4_000));
        assert!((tracker.utilization_today() - 1.0).abs() < 1e-12);

        let refused = tracker.try_record_trade(4_000);
        assert_eq!(refused.admission, TradeAdmission::DailyLimitReached);
        assert!(refused.is_rejected());
        assert_eq!(tracker.trades_today, 3);
        assert_eq!(tracker.total_recorded_trades, 3);
        assert_eq!(tracker.rejected_trades, 1);
        assert_eq!(tracker.peak_trades_in_day, 3);
        assert_eq!(tracker.days_with_trades, 1);
        assert_eq!(tracker.last_recorded_timestamp_ms, Some(3_000));
    }

    #[test]
    fn counter_resets_on_next_utc_day() {
        let mut tracker = MaxTradesPerDayTracker::new(2);
        assert!(tracker.try_record_trade(DAY - 2).is_allowed());
        assert!(tracker.try_record_trade(DAY - 1).is_allowed());
        assert!(!tracker.can_trade_at(DAY - 1));
        // The first millisecond of the next UTC day has a fresh allowance.
        assert!(tracker.can_trade_at(DAY));
        assert_eq!(tracker.remaining_at(DAY), 2);
        assert_eq!(tracker.trades_at(DAY), 0);
        let outcome = tracker.try_record_trade(DAY);
        assert!(outcome.is_allowed());
        assert_eq!(outcome.day_index, 1);
        assert_eq!(tracker.trades_today, 1);
        assert_eq!(tracker.total_recorded_trades, 3);
        assert_eq!(tracker.peak_trades_in_day, 2);
        assert_eq!(tracker.days_with_trades, 2);
        assert_eq!(tracker.next_reset_timestamp_ms(), Some(2 * DAY));
        assert_eq!(tracker.millis_until_reset_at(DAY), DAY);
        assert_eq!(tracker.millis_until_reset_at(2 * DAY - 5), 5);
        // Skipping whole days also rolls over cleanly.
        assert!(tracker.roll_over_to(10 * DAY));
        assert_eq!(tracker.current_day_index, Some(10));
        assert_eq!(tracker.trades_today, 0);
        assert!(!tracker.roll_over_to(10 * DAY + 1));
    }

    #[test]
    fn zero_limit_blocks_everything() {
        let mut tracker = MaxTradesPerDayTracker::new(0);
        assert!(!tracker.can_trade_at(0));
        assert!(tracker.is_exhausted_at(0));
        assert!((tracker.utilization_at(0) - 1.0).abs() < 1e-12);
        let outcome = tracker.try_record_trade(0);
        assert_eq!(outcome.admission, TradeAdmission::DailyLimitReached);
        assert_eq!(tracker.trades_today, 0);
        assert_eq!(tracker.total_recorded_trades, 0);
        assert_eq!(tracker.rejected_trades, 1);
        // Raising the limit afterwards re-opens the same day.
        assert_eq!(tracker.set_max_trades_per_day(1), 0);
        assert!(tracker.try_record_trade(1).is_allowed());
    }

    #[test]
    fn stale_timestamp_cannot_rewind_counter() {
        let mut tracker = MaxTradesPerDayTracker::new(1);
        assert!(tracker.try_record_trade(5 * DAY).is_allowed());
        // Yesterday's timestamp must not reset today's exhausted count.
        let stale = tracker.try_record_trade(4 * DAY);
        assert_eq!(stale.admission, TradeAdmission::StaleTimestamp);
        assert_eq!(stale.remaining_today, 0);
        assert_eq!(tracker.current_day_index, Some(5));
        assert_eq!(tracker.trades_today, 1);
        assert_eq!(tracker.stale_rejected_trades, 1);
        assert_eq!(tracker.rejected_trades, 1);
        assert_eq!(tracker.remaining_at(4 * DAY), 0);
        assert_eq!(
            tracker.decision_at(4 * DAY).admission,
            TradeAdmission::StaleTimestamp
        );
        assert!(!tracker.roll_over_to(4 * DAY));
        // Out-of-order timestamps inside the current day are fine.
        let mut roomy = MaxTradesPerDayTracker::new(3);
        assert!(roomy.try_record_trade(5 * DAY + 9_000).is_allowed());
        assert!(roomy.try_record_trade(5 * DAY + 1_000).is_allowed());
        assert_eq!(roomy.trades_today, 2);
        assert_eq!(roomy.last_recorded_timestamp_ms, Some(5 * DAY + 9_000));
    }

    #[test]
    fn history_helpers_count_per_utc_day() {
        let history = [0, 1_000, DAY - 1, DAY, DAY + 1, DAY + 2, 3 * DAY, -1];
        assert_eq!(count_trades_on_utc_day(&history, 0), 3);
        assert_eq!(count_trades_on_same_utc_day(&history, DAY + 50), 3);
        assert_eq!(count_trades_on_utc_day(&history, 2), 0);
        assert_eq!(busiest_utc_day_count(&history), 3);
        assert_eq!(distinct_utc_day_count(&history), 4);
        assert_eq!(first_utc_day_over_limit(&history, 2), Some(0));
        assert_eq!(first_utc_day_over_limit(&history, 3), None);
        assert!(exceeds_limit_on_any_utc_day(&history, 2));
        assert!(!exceeds_limit_on_any_utc_day(&history, 3));
        assert_eq!(remaining_trades_on_utc_day(5, &history, 0), 2);
        assert_eq!(remaining_trades_on_utc_day(2, &history, 0), 0);
        assert_eq!(sorted_utc_day_indices(&[DAY, 0, DAY]), vec![0, 1, 1]);
        // Empty history is well-defined everywhere.
        assert_eq!(busiest_utc_day_count(&[]), 0);
        assert_eq!(distinct_utc_day_count(&[]), 0);
        assert_eq!(first_utc_day_over_limit(&[], 0), None);
        assert_eq!(remaining_trades_on_utc_day(4, &[], 0), 4);
    }

    #[test]
    fn from_timestamps_replays_chronologically() {
        // Deliberately unordered: three trades on day 0, one on day 1.
        let history = [DAY + 5, 3_000, 1_000, 2_000];
        let tracker = MaxTradesPerDayTracker::from_timestamps(2, &history);
        assert_eq!(tracker.current_day_index, Some(1));
        assert_eq!(tracker.trades_today, 1);
        assert_eq!(tracker.total_recorded_trades, 3);
        assert_eq!(tracker.rejected_trades, 1);
        assert_eq!(tracker.peak_trades_in_day, 2);
        assert_eq!(tracker.days_with_trades, 2);
        assert_eq!(tracker.remaining_at(DAY + 6), 1);
        let empty = MaxTradesPerDayTracker::from_timestamps(2, &[]);
        assert_eq!(empty.current_day_index, None);
        assert_eq!(empty.remaining_today(), 2);
    }

    #[test]
    fn changing_limit_and_resets() {
        let mut tracker = MaxTradesPerDayTracker::default();
        assert_eq!(tracker.max_trades_per_day, DEFAULT_MAX_TRADES_PER_DAY);
        assert_eq!(
            tracker.set_max_trades_per_day(4),
            DEFAULT_MAX_TRADES_PER_DAY
        );
        for step in 0..3 {
            assert!(tracker.try_record_trade(step * 1_000).is_allowed());
        }
        assert!((tracker.utilization_today() - 0.75).abs() < 1e-12);
        // Lowering below today's count blocks the rest of the day and can
        // push utilization above 1.0 without panicking.
        tracker.set_max_trades_per_day(2);
        assert!(!tracker.can_trade_at(9_000));
        assert!((tracker.utilization_today() - 1.5).abs() < 1e-12);
        tracker.reset_today_count();
        assert_eq!(tracker.trades_today, 0);
        assert!(tracker.can_trade_at(9_000));
        assert_eq!(tracker.total_recorded_trades, 3);
        tracker.reset_all();
        assert_eq!(tracker.max_trades_per_day, 2);
        assert_eq!(tracker.current_day_index, None);
        assert_eq!(tracker.total_recorded_trades, 0);
        assert_eq!(tracker.next_reset_timestamp_ms(), None);
    }

    #[test]
    fn extreme_timestamps_do_not_panic() {
        let mut tracker = MaxTradesPerDayTracker::new(1);
        assert!(tracker.try_record_trade(i64::MAX).is_allowed());
        let stale = tracker.try_record_trade(i64::MIN);
        assert_eq!(stale.admission, TradeAdmission::StaleTimestamp);
        assert_eq!(utc_day_start_millis(i64::MAX), i64::MAX);
        assert_eq!(utc_day_end_millis_exclusive(i64::MAX), i64::MAX);
        let until = millis_until_next_utc_day(i64::MIN);
        assert!((1..=DAY).contains(&until));
        assert!(tracker.millis_until_reset_at(i64::MAX) >= 0);
        assert_eq!(count_trades_on_utc_day(&[i64::MIN, i64::MAX], 0), 0);
    }
}
