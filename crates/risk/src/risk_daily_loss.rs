//! Daily loss limit tracking for the risk engine.
//!
//! A [`DailyLossTracker`] accumulates realized profit and loss for one
//! trading day at a time and reports whether the configured daily loss
//! limit is being approached ([`LossStatus::Warning`]) or has been hit
//! ([`LossStatus::Breached`]). Once breached, callers are expected to stop
//! opening new positions for the rest of that day; this module only tracks
//! and reports, it never places orders.
//!
//! The tracker is market-agnostic and clock-agnostic: the caller supplies
//! an opaque day index (`i64`, for example days since the Unix epoch in the
//! account's timezone) with every recorded result. Supplying a later day
//! rolls the tracker over to a fresh day and archives the finished day's
//! [`DailyLossSnapshot`]; supplying an earlier day is rejected so stale
//! fills cannot silently rewrite history. Profits offset losses, so the
//! limit applies to the day's *net* realized PnL.

use std::fmt;

/// Default fraction of the limit at which [`LossStatus::Warning`] starts.
pub const DEFAULT_WARNING_FRACTION: f64 = 0.8;

/// Seconds in one day, for use with [`day_index_from_unix_seconds`].
pub const SECONDS_PER_DAY: i64 = 86_400;

/// Errors returned by [`DailyLossTracker`] operations.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DailyLossError {
    /// The daily loss limit was not a positive, finite amount.
    InvalidLimit,
    /// The warning fraction was not finite and within `(0.0, 1.0]`.
    InvalidWarningFraction,
    /// A recorded PnL value was NaN or infinite.
    NonFinitePnl,
    /// A loss/profit amount was negative, NaN, or infinite.
    InvalidAmount,
    /// A result was supplied for a day earlier than the current day.
    StaleDay {
        /// The tracker's current day index.
        current_day: i64,
        /// The rejected, earlier day index.
        supplied_day: i64,
    },
    /// Accumulating the result would overflow to a non-finite total.
    Overflow,
}

impl fmt::Display for DailyLossError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidLimit => write!(f, "daily loss limit must be positive and finite"),
            Self::InvalidWarningFraction => {
                write!(f, "warning fraction must be finite and within (0.0, 1.0]")
            }
            Self::NonFinitePnl => write!(f, "recorded PnL must be finite"),
            Self::InvalidAmount => write!(f, "amount must be finite and non-negative"),
            Self::StaleDay {
                current_day,
                supplied_day,
            } => write!(
                f,
                "stale day {supplied_day}: tracker is already on day {current_day}",
            ),
            Self::Overflow => write!(f, "accumulated PnL would overflow"),
        }
    }
}

impl std::error::Error for DailyLossError {}

/// How close the current day's net loss is to the configured limit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LossStatus {
    /// Net loss is below the warning threshold.
    WithinLimit,
    /// Net loss has reached the warning fraction of the limit.
    Warning,
    /// Net loss has reached or exceeded the limit; trading should halt
    /// for the rest of the day.
    Breached,
}

impl LossStatus {
    /// Returns `true` when the daily loss limit has been reached.
    #[must_use]
    pub fn is_breached(self) -> bool {
        matches!(self, Self::Breached)
    }

    /// Returns `true` when new trading should still be allowed.
    #[must_use]
    pub fn allows_trading(self) -> bool {
        !self.is_breached()
    }
}

/// An immutable view of one day's accumulated results.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DailyLossSnapshot {
    /// Day index this snapshot belongs to, if any result was recorded.
    pub day: Option<i64>,
    /// Net realized PnL for the day (profits minus losses).
    pub net_pnl: f64,
    /// Sum of all profitable results for the day.
    pub gross_profit: f64,
    /// Sum of all losing results for the day, as a positive amount.
    pub gross_loss: f64,
    /// Net loss for the day: `max(0.0, -net_pnl)`.
    pub loss_today: f64,
    /// Loss budget left before the limit is hit, never negative.
    pub remaining_budget: f64,
    /// `loss_today / limit`; may exceed `1.0` once breached.
    pub utilization: f64,
    /// Number of results recorded for the day.
    pub trade_count: u64,
    /// Most negative single result of the day, or `0.0` if none.
    pub worst_trade_pnl: f64,
    /// Limit status implied by this snapshot.
    pub status: LossStatus,
}

/// Tracks realized PnL against a per-day loss limit.
///
/// Construct with [`DailyLossTracker::new`], feed every closed trade's
/// realized PnL through [`DailyLossTracker::record_pnl`] together with the
/// current day index, and check [`DailyLossTracker::status`] (or the status
/// returned from recording) before allowing further trading.
#[derive(Debug, Clone, PartialEq)]
pub struct DailyLossTracker {
    limit: f64,
    warning_fraction: f64,
    current_day: Option<i64>,
    net_pnl: f64,
    gross_profit: f64,
    gross_loss: f64,
    trade_count: u64,
    worst_trade_pnl: f64,
    last_completed: Option<DailyLossSnapshot>,
}

impl DailyLossTracker {
    /// Creates a tracker with the given positive daily loss `limit` and
    /// the [`DEFAULT_WARNING_FRACTION`] warning threshold.
    ///
    /// # Errors
    ///
    /// Returns [`DailyLossError::InvalidLimit`] if `limit` is not positive
    /// and finite.
    pub fn new(limit: f64) -> Result<Self, DailyLossError> {
        Self::with_warning_fraction(limit, DEFAULT_WARNING_FRACTION)
    }

    /// Creates a tracker with an explicit warning threshold, expressed as
    /// a fraction of `limit` within `(0.0, 1.0]`.
    ///
    /// # Errors
    ///
    /// Returns [`DailyLossError::InvalidLimit`] or
    /// [`DailyLossError::InvalidWarningFraction`] for invalid inputs.
    pub fn with_warning_fraction(
        limit: f64,
        warning_fraction: f64,
    ) -> Result<Self, DailyLossError> {
        if !limit.is_finite() || limit <= 0.0 {
            return Err(DailyLossError::InvalidLimit);
        }
        validate_warning_fraction(warning_fraction)?;
        Ok(Self {
            limit,
            warning_fraction,
            current_day: None,
            net_pnl: 0.0,
            gross_profit: 0.0,
            gross_loss: 0.0,
            trade_count: 0,
            worst_trade_pnl: 0.0,
            last_completed: None,
        })
    }

    /// Changes the warning threshold fraction for subsequent status checks.
    ///
    /// # Errors
    ///
    /// Returns [`DailyLossError::InvalidWarningFraction`] if the fraction
    /// is not finite and within `(0.0, 1.0]`.
    pub fn set_warning_fraction(&mut self, warning_fraction: f64) -> Result<(), DailyLossError> {
        validate_warning_fraction(warning_fraction)?;
        self.warning_fraction = warning_fraction;
        Ok(())
    }

    /// Records one realized PnL result (`pnl > 0.0` is a profit,
    /// `pnl < 0.0` is a loss) for `day` and returns the updated status.
    ///
    /// A `day` later than the current day first rolls the tracker over:
    /// the finished day is archived (see
    /// [`DailyLossTracker::last_completed_day`]) and counters restart at
    /// zero before this result is applied.
    ///
    /// # Errors
    ///
    /// Returns [`DailyLossError::NonFinitePnl`] for NaN/infinite `pnl`,
    /// [`DailyLossError::StaleDay`] for a day earlier than the current
    /// day, and [`DailyLossError::Overflow`] if accumulation would become
    /// non-finite. On error the tracker is left unchanged.
    pub fn record_pnl(&mut self, day: i64, pnl: f64) -> Result<LossStatus, DailyLossError> {
        if !pnl.is_finite() {
            return Err(DailyLossError::NonFinitePnl);
        }
        self.check_day(day)?;
        // Validate accumulation before mutating, so an overflow (or a
        // rollover followed by one) never leaves partial state behind.
        let (base_net, base_profit, base_loss) = if self.current_day == Some(day) {
            (self.net_pnl, self.gross_profit, self.gross_loss)
        } else {
            (0.0, 0.0, 0.0)
        };
        let new_net = base_net + pnl;
        let new_profit = if pnl > 0.0 {
            base_profit + pnl
        } else {
            base_profit
        };
        let new_loss = if pnl < 0.0 {
            base_loss + (-pnl)
        } else {
            base_loss
        };
        if !new_net.is_finite() || !new_profit.is_finite() || !new_loss.is_finite() {
            return Err(DailyLossError::Overflow);
        }

        self.rollover_to(day);
        self.net_pnl = new_net;
        self.gross_profit = new_profit;
        self.gross_loss = new_loss;
        self.trade_count = self.trade_count.saturating_add(1);
        if pnl < self.worst_trade_pnl {
            self.worst_trade_pnl = pnl;
        }
        Ok(self.status())
    }

    /// Records a loss of `amount` (a non-negative magnitude) for `day`.
    ///
    /// # Errors
    ///
    /// Returns [`DailyLossError::InvalidAmount`] if `amount` is negative
    /// or non-finite; otherwise as [`DailyLossTracker::record_pnl`].
    pub fn record_loss(&mut self, day: i64, amount: f64) -> Result<LossStatus, DailyLossError> {
        validate_amount(amount)?;
        self.record_pnl(day, -amount)
    }

    /// Records a profit of `amount` (a non-negative magnitude) for `day`.
    ///
    /// # Errors
    ///
    /// Returns [`DailyLossError::InvalidAmount`] if `amount` is negative
    /// or non-finite; otherwise as [`DailyLossTracker::record_pnl`].
    pub fn record_profit(&mut self, day: i64, amount: f64) -> Result<LossStatus, DailyLossError> {
        validate_amount(amount)?;
        self.record_pnl(day, amount)
    }

    /// Records a batch of realized PnL results for `day`.
    ///
    /// The batch is atomic: every value is validated (and the accumulated
    /// total checked) before any of it is applied. An empty slice is a
    /// no-op that simply returns the current status without starting or
    /// rolling over a day.
    ///
    /// # Errors
    ///
    /// As [`DailyLossTracker::record_pnl`]; on error nothing is applied.
    pub fn record_many(&mut self, day: i64, pnls: &[f64]) -> Result<LossStatus, DailyLossError> {
        if pnls.is_empty() {
            return Ok(self.status());
        }
        if pnls.iter().any(|pnl| !pnl.is_finite()) {
            return Err(DailyLossError::NonFinitePnl);
        }
        self.check_day(day)?;
        // Dry-run the accumulation on a scratch copy for atomicity.
        let mut scratch = self.clone();
        for &pnl in pnls {
            scratch.record_pnl(day, pnl)?;
        }
        *self = scratch;
        Ok(self.status())
    }

    /// Manually starts a fresh day, archiving the current one if it had
    /// any recorded results. Starting the same day again also clears it,
    /// which makes this suitable for an explicit operator reset.
    ///
    /// # Errors
    ///
    /// Returns [`DailyLossError::StaleDay`] if `day` is earlier than the
    /// current day.
    pub fn reset_for_day(&mut self, day: i64) -> Result<(), DailyLossError> {
        self.check_day(day)?;
        if self.current_day.is_some() && self.trade_count > 0 {
            self.last_completed = Some(self.snapshot());
        }
        self.current_day = Some(day);
        self.clear_counters();
        Ok(())
    }

    /// Current limit status for the active day.
    #[must_use]
    pub fn status(&self) -> LossStatus {
        let loss = self.loss_today();
        if loss >= self.limit {
            LossStatus::Breached
        } else if loss >= self.limit * self.warning_fraction {
            LossStatus::Warning
        } else {
            LossStatus::WithinLimit
        }
    }

    /// Returns `true` when the daily loss limit has been reached.
    #[must_use]
    pub fn is_breached(&self) -> bool {
        self.status().is_breached()
    }

    /// Returns `true` when new trading should still be allowed today.
    #[must_use]
    pub fn can_trade(&self) -> bool {
        self.status().allows_trading()
    }

    /// Status that would result if an additional loss of `amount` were
    /// realized right now, without recording anything.
    ///
    /// # Errors
    ///
    /// Returns [`DailyLossError::InvalidAmount`] if `amount` is negative
    /// or non-finite.
    pub fn projected_status(&self, amount: f64) -> Result<LossStatus, DailyLossError> {
        validate_amount(amount)?;
        let projected_loss = (amount - self.net_pnl).max(0.0);
        if projected_loss >= self.limit {
            Ok(LossStatus::Breached)
        } else if projected_loss >= self.limit * self.warning_fraction {
            Ok(LossStatus::Warning)
        } else {
            Ok(LossStatus::WithinLimit)
        }
    }

    /// Returns `true` if an additional loss of `amount` would reach the
    /// daily limit. Useful for sizing or rejecting a trade whose worst
    /// case would end the day.
    ///
    /// # Errors
    ///
    /// Returns [`DailyLossError::InvalidAmount`] if `amount` is negative
    /// or non-finite.
    pub fn would_breach(&self, amount: f64) -> Result<bool, DailyLossError> {
        Ok(self.projected_status(amount)?.is_breached())
    }

    /// Snapshot of the active day (all zeros before the first result).
    #[must_use]
    pub fn snapshot(&self) -> DailyLossSnapshot {
        DailyLossSnapshot {
            day: self.current_day,
            net_pnl: self.net_pnl,
            gross_profit: self.gross_profit,
            gross_loss: self.gross_loss,
            loss_today: self.loss_today(),
            remaining_budget: self.remaining_budget(),
            utilization: self.utilization(),
            trade_count: self.trade_count,
            worst_trade_pnl: self.worst_trade_pnl,
            status: self.status(),
        }
    }

    /// Snapshot of the most recently finished day, if a rollover or reset
    /// has archived one.
    #[must_use]
    pub fn last_completed_day(&self) -> Option<DailyLossSnapshot> {
        self.last_completed
    }

    /// Configured daily loss limit.
    #[must_use]
    pub fn limit(&self) -> f64 {
        self.limit
    }

    /// Configured warning threshold as a fraction of the limit.
    #[must_use]
    pub fn warning_fraction(&self) -> f64 {
        self.warning_fraction
    }

    /// Day index currently being tracked, if any result was recorded.
    #[must_use]
    pub fn current_day(&self) -> Option<i64> {
        self.current_day
    }

    /// Net realized PnL for the active day.
    #[must_use]
    pub fn net_pnl(&self) -> f64 {
        self.net_pnl
    }

    /// Sum of profitable results for the active day.
    #[must_use]
    pub fn gross_profit(&self) -> f64 {
        self.gross_profit
    }

    /// Sum of losing results for the active day, as a positive amount.
    #[must_use]
    pub fn gross_loss(&self) -> f64 {
        self.gross_loss
    }

    /// Net loss for the active day: `max(0.0, -net_pnl)`.
    #[must_use]
    pub fn loss_today(&self) -> f64 {
        (-self.net_pnl).max(0.0)
    }

    /// Loss budget left before the limit is hit, never negative.
    #[must_use]
    pub fn remaining_budget(&self) -> f64 {
        (self.limit - self.loss_today()).max(0.0)
    }

    /// Fraction of the limit consumed by today's net loss; may exceed
    /// `1.0` once breached.
    #[must_use]
    pub fn utilization(&self) -> f64 {
        self.loss_today() / self.limit
    }

    /// Number of results recorded for the active day.
    #[must_use]
    pub fn trade_count(&self) -> u64 {
        self.trade_count
    }

    /// Most negative single result of the active day, or `0.0` if none.
    #[must_use]
    pub fn worst_trade_pnl(&self) -> f64 {
        self.worst_trade_pnl
    }

    fn check_day(&self, day: i64) -> Result<(), DailyLossError> {
        match self.current_day {
            Some(current_day) if day < current_day => Err(DailyLossError::StaleDay {
                current_day,
                supplied_day: day,
            }),
            _ => Ok(()),
        }
    }

    fn rollover_to(&mut self, day: i64) {
        if self.current_day == Some(day) {
            return;
        }
        if self.current_day.is_some() && self.trade_count > 0 {
            self.last_completed = Some(self.snapshot());
        }
        self.current_day = Some(day);
        self.clear_counters();
    }

    fn clear_counters(&mut self) {
        self.net_pnl = 0.0;
        self.gross_profit = 0.0;
        self.gross_loss = 0.0;
        self.trade_count = 0;
        self.worst_trade_pnl = 0.0;
    }
}

/// Validates a warning threshold fraction.
fn validate_warning_fraction(fraction: f64) -> Result<(), DailyLossError> {
    if !fraction.is_finite() || fraction <= 0.0 || fraction > 1.0 {
        return Err(DailyLossError::InvalidWarningFraction);
    }
    Ok(())
}

/// Validates a non-negative loss/profit magnitude.
fn validate_amount(amount: f64) -> Result<(), DailyLossError> {
    if !amount.is_finite() || amount < 0.0 {
        return Err(DailyLossError::InvalidAmount);
    }
    Ok(())
}

/// Converts a Unix timestamp to a day index in a fixed UTC offset, for
/// callers that want calendar-day boundaries in local time.
///
/// `utc_offset_minutes` is minutes east of UTC (for example `360` for
/// UTC+06:00, `-300` for UTC-05:00). Returns `None` on arithmetic
/// overflow. Daylight-saving transitions are the caller's concern; this
/// helper applies one fixed offset.
#[must_use]
pub fn day_index_from_unix_seconds(unix_seconds: i64, utc_offset_minutes: i32) -> Option<i64> {
    let offset_seconds = i64::from(utc_offset_minutes).checked_mul(60)?;
    let adjusted = unix_seconds.checked_add(offset_seconds)?;
    Some(adjusted.div_euclid(SECONDS_PER_DAY))
}

/// Returns `loss / limit` when both inputs are usable (`limit` positive
/// and finite, `loss` non-negative and finite), otherwise `None`.
#[must_use]
pub fn loss_utilization(loss: f64, limit: f64) -> Option<f64> {
    if !limit.is_finite() || limit <= 0.0 || !loss.is_finite() || loss < 0.0 {
        return None;
    }
    Some(loss / limit)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_close(actual: f64, expected: f64) {
        assert!(
            (actual - expected).abs() < 1e-9,
            "expected {expected}, got {actual}"
        );
    }

    #[test]
    fn losses_accumulate_until_limit_breaches() {
        let mut tracker = DailyLossTracker::new(100.0).expect("valid limit");
        assert_eq!(tracker.status(), LossStatus::WithinLimit);
        assert!(tracker.can_trade());

        assert_eq!(
            tracker.record_pnl(10, -40.0).expect("record"),
            LossStatus::WithinLimit
        );
        // 85 of 100 consumed: past the 80% warning threshold.
        assert_eq!(
            tracker.record_pnl(10, -45.0).expect("record"),
            LossStatus::Warning
        );
        assert!(tracker.can_trade());
        assert_close(tracker.loss_today(), 85.0);
        assert_close(tracker.remaining_budget(), 15.0);
        assert_close(tracker.utilization(), 0.85);

        // Reaching the limit exactly is a breach.
        assert_eq!(
            tracker.record_pnl(10, -15.0).expect("record"),
            LossStatus::Breached
        );
        assert!(tracker.is_breached());
        assert!(!tracker.can_trade());
        assert_close(tracker.remaining_budget(), 0.0);
        assert_eq!(tracker.trade_count(), 3);
        assert_close(tracker.worst_trade_pnl(), -45.0);
    }

    #[test]
    fn profits_offset_losses_on_a_net_basis() {
        let mut tracker = DailyLossTracker::new(100.0).expect("valid limit");
        tracker.record_loss(1, 90.0).expect("loss");
        assert_eq!(tracker.status(), LossStatus::Warning);

        tracker.record_profit(1, 50.0).expect("profit");
        assert_eq!(tracker.status(), LossStatus::WithinLimit);
        assert_close(tracker.net_pnl(), -40.0);
        assert_close(tracker.gross_loss(), 90.0);
        assert_close(tracker.gross_profit(), 50.0);

        // A net-profitable day has no loss and a full budget.
        tracker.record_profit(1, 60.0).expect("profit");
        assert_close(tracker.loss_today(), 0.0);
        assert_close(tracker.remaining_budget(), 100.0);
        assert_close(tracker.utilization(), 0.0);
    }

    #[test]
    fn new_day_rolls_over_and_archives_previous_day() {
        let mut tracker = DailyLossTracker::new(50.0).expect("valid limit");
        tracker.record_pnl(7, -60.0).expect("record");
        assert!(tracker.is_breached());
        assert!(tracker.last_completed_day().is_none());

        // Next day starts clean even after a breached day.
        assert_eq!(
            tracker.record_pnl(8, -10.0).expect("record"),
            LossStatus::WithinLimit
        );
        assert_eq!(tracker.current_day(), Some(8));
        assert_close(tracker.net_pnl(), -10.0);
        assert_eq!(tracker.trade_count(), 1);

        let archived = tracker.last_completed_day().expect("archived day");
        assert_eq!(archived.day, Some(7));
        assert_close(archived.net_pnl, -60.0);
        assert_eq!(archived.status, LossStatus::Breached);
        assert_close(archived.utilization, 1.2);
    }

    #[test]
    fn stale_day_is_rejected_without_changing_state() {
        let mut tracker = DailyLossTracker::new(100.0).expect("valid limit");
        tracker.record_pnl(5, -20.0).expect("record");

        let err = tracker.record_pnl(4, -20.0).expect_err("stale day");
        assert_eq!(
            err,
            DailyLossError::StaleDay {
                current_day: 5,
                supplied_day: 4,
            }
        );
        assert_close(tracker.net_pnl(), -20.0);
        assert_eq!(tracker.trade_count(), 1);
        assert!(tracker.reset_for_day(4).is_err());
    }

    #[test]
    fn invalid_inputs_are_rejected() {
        assert_eq!(
            DailyLossTracker::new(0.0).expect_err("zero limit"),
            DailyLossError::InvalidLimit
        );
        assert_eq!(
            DailyLossTracker::new(f64::NAN).expect_err("nan limit"),
            DailyLossError::InvalidLimit
        );
        assert_eq!(
            DailyLossTracker::with_warning_fraction(100.0, 1.5).expect_err("fraction above one"),
            DailyLossError::InvalidWarningFraction
        );

        let mut tracker = DailyLossTracker::new(100.0).expect("valid limit");
        assert_eq!(
            tracker.record_pnl(1, f64::INFINITY).expect_err("infinite"),
            DailyLossError::NonFinitePnl
        );
        assert_eq!(
            tracker.record_loss(1, -5.0).expect_err("negative amount"),
            DailyLossError::InvalidAmount
        );
        assert_eq!(tracker.trade_count(), 0);
        assert_eq!(tracker.current_day(), None);
    }

    #[test]
    fn record_many_is_atomic_and_empty_is_noop() {
        let mut tracker = DailyLossTracker::new(100.0).expect("valid limit");

        // Empty batch: no day started, status unchanged.
        assert_eq!(
            tracker.record_many(3, &[]).expect("empty batch"),
            LossStatus::WithinLimit
        );
        assert_eq!(tracker.current_day(), None);

        assert_eq!(
            tracker
                .record_many(3, &[-30.0, 10.0, -20.0])
                .expect("batch"),
            LossStatus::WithinLimit
        );
        assert_close(tracker.net_pnl(), -40.0);
        assert_eq!(tracker.trade_count(), 3);

        // One bad value rejects the whole batch.
        assert!(tracker.record_many(3, &[-10.0, f64::NAN]).is_err());
        assert_close(tracker.net_pnl(), -40.0);
        assert_eq!(tracker.trade_count(), 3);
    }

    #[test]
    fn projected_status_and_would_breach_do_not_record() {
        let mut tracker = DailyLossTracker::new(100.0).expect("valid limit");
        tracker.record_pnl(2, 20.0).expect("profit");

        // A 100 loss against +20 net leaves an 80 net loss: warning only.
        assert_eq!(
            tracker.projected_status(100.0).expect("project"),
            LossStatus::Warning
        );
        assert!(!tracker.would_breach(100.0).expect("project"));
        assert!(tracker.would_breach(120.0).expect("project"));
        assert!(tracker.projected_status(-1.0).is_err());

        // Projection must not mutate the tracker.
        assert_close(tracker.net_pnl(), 20.0);
        assert_eq!(tracker.trade_count(), 1);
    }

    #[test]
    fn day_index_helper_handles_offsets_and_negative_time() {
        assert_eq!(day_index_from_unix_seconds(0, 0), Some(0));
        assert_eq!(day_index_from_unix_seconds(86_399, 0), Some(0));
        assert_eq!(day_index_from_unix_seconds(86_400, 0), Some(1));
        // UTC+06:00 pushes 18:00 UTC into the next local day.
        assert_eq!(day_index_from_unix_seconds(64_800, 360), Some(1));
        // Before the epoch, Euclidean division still floors correctly.
        assert_eq!(day_index_from_unix_seconds(-1, 0), Some(-1));
        assert_eq!(day_index_from_unix_seconds(i64::MAX, 60), None);
    }

    #[test]
    fn loss_utilization_helper_validates_inputs() {
        assert_close(loss_utilization(25.0, 100.0).expect("valid"), 0.25);
        assert!(loss_utilization(25.0, 0.0).is_none());
        assert!(loss_utilization(-1.0, 100.0).is_none());
        assert!(loss_utilization(f64::NAN, 100.0).is_none());
    }
}
