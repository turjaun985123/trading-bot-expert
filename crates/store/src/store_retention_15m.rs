//! Retention policy for 15-minute candles.
//!
//! Pure logic only: no network, no file I/O, no external crates. The store
//! layer owns persistence; this module only decides which stored 15m bars
//! (for example BTCUSDT 15m bars fetched from a testnet source) may be
//! pruned and which must be kept.
//!
//! A policy combines up to three rules:
//!
//! * **Keep last N bars** (`max_bars`): only the newest `N` bars survive.
//! * **Maximum age** (`max_age_ms`): bars that opened before
//!   `now_ms - max_age_ms` are pruned. The cutoff itself is inclusive, so a
//!   bar opening exactly at the cutoff is kept, and future-dated bars are
//!   always kept by the age rule.
//! * **Minimum keep floor** (`min_keep_bars`): the newest this many bars are
//!   kept unconditionally, overriding both rules above. This protects the
//!   warmup window a strategy needs (the first strategy is an MA crossover
//!   with fast 9 / slow 21, so a floor well above 21 bars is prudent).
//!
//! When both `max_bars` and `max_age_ms` are set, a bar must pass both
//! rules (logical AND) unless the minimum-keep floor protects it.
//!
//! Safety stance: an invalid policy never causes data loss. Planning with
//! an invalid policy keeps every bar; callers should still call
//! [`RetentionPolicy15m::validate`] and surface the error.

use std::fmt;

/// Length of one 15-minute bar in milliseconds.
pub const BAR_INTERVAL_MS: i64 = 15 * 60 * 1_000;
/// Number of 15m bars in one hour.
pub const BARS_PER_HOUR: usize = 4;
/// Number of 15m bars in one day.
pub const BARS_PER_DAY: usize = 96;
/// Number of 15m bars in one week (7 days).
pub const BARS_PER_WEEK: usize = 672;
/// Number of 15m bars in 30 days.
pub const BARS_PER_30_DAYS: usize = 2_880;
/// Number of 15m bars in 365 days.
pub const BARS_PER_YEAR: usize = 35_040;
/// Default cap on stored bars (10,000 bars is about 104 days of 15m data).
pub const DEFAULT_MAX_BARS: usize = 10_000;
/// Default maximum bar age: 180 days in milliseconds.
pub const DEFAULT_MAX_AGE_MS: i64 = 180 * 24 * 60 * 60 * 1_000;
/// Default minimum-keep floor, comfortably above MA warmup needs.
pub const DEFAULT_MIN_KEEP_BARS: usize = 250;
/// Fast period of the first strategy (MA crossover).
pub const MA_FAST_PERIOD: usize = 9;
/// Slow period of the first strategy (MA crossover).
pub const MA_SLOW_PERIOD: usize = 21;

/// Why a retention policy (or a retention operation) is invalid.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RetentionError {
    /// `max_age_ms` was set to zero or a negative value.
    NonPositiveMaxAge {
        /// The offending maximum age in milliseconds.
        max_age_ms: i64,
    },
    /// `max_bars` was `Some(0)` with no minimum-keep floor, which would
    /// prune every bar. Refused as almost certainly a configuration bug.
    ZeroMaxBarsWithoutFloor,
    /// Items and their open times had different lengths.
    LengthMismatch {
        /// Number of items supplied.
        items: usize,
        /// Number of open times supplied.
        open_times: usize,
    },
}

impl fmt::Display for RetentionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NonPositiveMaxAge { max_age_ms } => {
                write!(f, "max_age_ms must be positive, got {max_age_ms}")
            }
            Self::ZeroMaxBarsWithoutFloor => {
                write!(
                    f,
                    "max_bars of 0 with no min_keep_bars floor prunes all bars"
                )
            }
            Self::LengthMismatch { items, open_times } => {
                write!(
                    f,
                    "length mismatch: {items} items but {open_times} open times"
                )
            }
        }
    }
}

impl std::error::Error for RetentionError {}

/// Retention policy for a series of 15m candles.
///
/// All fields are public so the store layer can persist or display them
/// directly; use [`RetentionPolicy15m::validate`] before applying a policy
/// that came from configuration.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RetentionPolicy15m {
    /// Keep at most this many of the newest bars. `None` means no count cap.
    pub max_bars: Option<usize>,
    /// Prune bars that opened more than this many milliseconds before
    /// `now_ms`. `None` means no age cap. Must be positive when set.
    pub max_age_ms: Option<i64>,
    /// Always keep at least this many of the newest bars, even if the
    /// count or age rule would prune them.
    pub min_keep_bars: usize,
}

impl Default for RetentionPolicy15m {
    fn default() -> Self {
        Self::standard()
    }
}

impl RetentionPolicy15m {
    /// Build a policy from its three rules.
    pub fn new(max_bars: Option<usize>, max_age_ms: Option<i64>, min_keep_bars: usize) -> Self {
        Self {
            max_bars,
            max_age_ms,
            min_keep_bars,
        }
    }

    /// The standard policy: last 10,000 bars, at most 180 days old, with a
    /// 250-bar floor. The count cap binds first (about 104 days).
    pub fn standard() -> Self {
        Self::new(
            Some(DEFAULT_MAX_BARS),
            Some(DEFAULT_MAX_AGE_MS),
            DEFAULT_MIN_KEEP_BARS,
        )
    }

    /// Short-term policy: one week of bars, one week maximum age, one day
    /// of bars always kept.
    pub fn short_term() -> Self {
        Self::new(
            Some(BARS_PER_WEEK),
            Some(7 * 24 * 60 * 60 * 1_000),
            BARS_PER_DAY,
        )
    }

    /// Long-term policy: one year of bars, one year maximum age, one week
    /// of bars always kept.
    pub fn long_term() -> Self {
        Self::new(
            Some(BARS_PER_YEAR),
            Some(365 * 24 * 60 * 60 * 1_000),
            BARS_PER_WEEK,
        )
    }

    /// Keep everything: no count cap, no age cap, no floor needed.
    pub fn unlimited() -> Self {
        Self::new(None, None, 0)
    }

    /// Keep only the newest `n` bars, regardless of age.
    pub fn keep_last_n(n: usize) -> Self {
        Self::new(Some(n), None, 0)
    }

    /// Keep only bars younger than `max_age_ms`, regardless of count.
    pub fn max_age_only(max_age_ms: i64) -> Self {
        Self::new(None, Some(max_age_ms), 0)
    }

    /// Return a copy with a different minimum-keep floor.
    pub fn with_min_keep_bars(mut self, min_keep_bars: usize) -> Self {
        self.min_keep_bars = min_keep_bars;
        self
    }

    /// Return a copy with a different count cap.
    pub fn with_max_bars(mut self, max_bars: Option<usize>) -> Self {
        self.max_bars = max_bars;
        self
    }

    /// Return a copy with a different age cap.
    pub fn with_max_age_ms(mut self, max_age_ms: Option<i64>) -> Self {
        self.max_age_ms = max_age_ms;
        self
    }

    /// Check the policy for configuration errors.
    ///
    /// A `min_keep_bars` larger than `max_bars` is not an error: the floor
    /// wins and effectively raises the cap (see
    /// [`RetentionPolicy15m::effective_max_bars`]).
    pub fn validate(&self) -> Result<(), RetentionError> {
        if let Some(max_age_ms) = self.max_age_ms {
            if max_age_ms <= 0 {
                return Err(RetentionError::NonPositiveMaxAge { max_age_ms });
            }
        }
        if self.max_bars == Some(0) && self.min_keep_bars == 0 {
            return Err(RetentionError::ZeroMaxBarsWithoutFloor);
        }
        Ok(())
    }

    /// True when neither a count cap nor an age cap is set.
    pub fn is_unlimited(&self) -> bool {
        self.max_bars.is_none() && self.max_age_ms.is_none()
    }

    /// The count cap after applying the minimum-keep floor: the floor can
    /// raise the cap, never lower it.
    pub fn effective_max_bars(&self) -> Option<usize> {
        self.max_bars.map(|max| max.max(self.min_keep_bars))
    }

    /// Oldest open time (inclusive) the age rule keeps at `now_ms`, or
    /// `None` when there is no age cap. Saturates instead of overflowing.
    pub fn cutoff_ms(&self, now_ms: i64) -> Option<i64> {
        self.max_age_ms
            .map(|max_age_ms| now_ms.saturating_sub(max_age_ms))
    }

    /// True when a bar opening at `open_time_ms` passes the age rule at
    /// `now_ms`. Future-dated bars pass; the cutoff bar itself passes.
    pub fn should_keep_by_age(&self, open_time_ms: i64, now_ms: i64) -> bool {
        match self.cutoff_ms(now_ms) {
            Some(cutoff) => open_time_ms >= cutoff,
            None => true,
        }
    }

    /// Time span covered by the count cap, in milliseconds, if capped.
    pub fn window_ms_for_max_bars(&self) -> Option<i64> {
        self.effective_max_bars().map(window_ms_for_bars)
    }

    /// Days of 15m data the count cap covers, if capped.
    pub fn estimated_days_covered(&self) -> Option<f64> {
        self.effective_max_bars().map(days_covered_by_bars)
    }
}

/// The outcome of planning a prune: which indices to keep, which to drop.
///
/// Both index lists are sorted ascending, so they can be applied directly
/// to a slice or used with binary search.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrunePlan {
    /// Indices of bars to keep, ascending.
    pub keep_indices: Vec<usize>,
    /// Indices of bars to prune, ascending.
    pub prune_indices: Vec<usize>,
    /// Age cutoff that was applied, if the policy had an age cap.
    pub cutoff_ms: Option<i64>,
    /// Count cap that was applied, after the minimum-keep floor.
    pub effective_max_bars: Option<usize>,
}

impl PrunePlan {
    /// Number of bars kept.
    pub fn keep_count(&self) -> usize {
        self.keep_indices.len()
    }

    /// Number of bars pruned.
    pub fn prune_count(&self) -> usize {
        self.prune_indices.len()
    }

    /// Total bars considered.
    pub fn total_count(&self) -> usize {
        self.keep_count().saturating_add(self.prune_count())
    }

    /// True when the plan considered no bars at all.
    pub fn is_empty(&self) -> bool {
        self.total_count() == 0
    }

    /// True when nothing would be pruned.
    pub fn is_noop(&self) -> bool {
        self.prune_indices.is_empty()
    }

    /// True when `index` is in the keep set.
    pub fn keeps(&self, index: usize) -> bool {
        self.keep_indices.binary_search(&index).is_ok()
    }

    /// True when `index` is in the prune set.
    pub fn prunes(&self, index: usize) -> bool {
        self.prune_indices.binary_search(&index).is_ok()
    }

    /// Open time of the oldest kept bar, given the planned open times.
    pub fn oldest_kept_open_time(&self, open_times: &[i64]) -> Option<i64> {
        self.keep_indices
            .iter()
            .filter_map(|&index| open_times.get(index).copied())
            .min()
    }

    /// Open time of the newest kept bar, given the planned open times.
    pub fn newest_kept_open_time(&self, open_times: &[i64]) -> Option<i64> {
        self.keep_indices
            .iter()
            .filter_map(|&index| open_times.get(index).copied())
            .max()
    }
}

/// Number of 15m bars in `days` days (saturating).
pub fn bars_for_days(days: usize) -> usize {
    days.saturating_mul(BARS_PER_DAY)
}

/// Number of 15m bars in `hours` hours (saturating).
pub fn bars_for_hours(hours: usize) -> usize {
    hours.saturating_mul(BARS_PER_HOUR)
}

/// Days of 15m data covered by `bars` bars.
pub fn days_covered_by_bars(bars: usize) -> f64 {
    bars as f64 / BARS_PER_DAY as f64
}

/// Time span covered by `bars` consecutive 15m bars, in milliseconds
/// (saturating; absurd bar counts clamp instead of overflowing).
pub fn window_ms_for_bars(bars: usize) -> i64 {
    let bars_i64 = i64::try_from(bars).unwrap_or(i64::MAX);
    bars_i64.saturating_mul(BAR_INTERVAL_MS)
}

/// Rough storage size for `bars` bars at `bytes_per_bar` each (saturating).
pub fn approx_storage_bytes(bars: usize, bytes_per_bar: usize) -> usize {
    bars.saturating_mul(bytes_per_bar)
}

/// Recommended warmup bars for an MA crossover: five times the slower
/// period, so the slow average is well settled before signals are trusted.
/// For fast 9 / slow 21 this is 105 bars. Zero periods yield zero.
pub fn recommended_warmup_bars(fast_period: usize, slow_period: usize) -> usize {
    let base = fast_period.max(slow_period);
    base.saturating_mul(5)
}

/// True when `open_time_ms` sits exactly on a 15m boundary.
pub fn is_aligned_to_15m(open_time_ms: i64) -> bool {
    open_time_ms.rem_euclid(BAR_INTERVAL_MS) == 0
}

/// The 15m boundary at or before `timestamp_ms` (saturating at the
/// extremes instead of overflowing).
pub fn align_down_to_15m(timestamp_ms: i64) -> i64 {
    timestamp_ms.saturating_sub(timestamp_ms.rem_euclid(BAR_INTERVAL_MS))
}

/// Per-bar keep/prune mask for `open_times` under `policy` at `now_ms`.
///
/// Works for unsorted input: bars are ranked newest-first by open time
/// (ties broken by later index first), the newest `min_keep_bars` are
/// always kept, and the rest must pass both the count cap and the age cap.
/// An invalid policy keeps every bar (fail-safe against data loss).
pub fn retain_mask(open_times: &[i64], now_ms: i64, policy: &RetentionPolicy15m) -> Vec<bool> {
    let count = open_times.len();
    if count == 0 {
        return Vec::new();
    }
    if policy.validate().is_err() || policy.is_unlimited() {
        return vec![true; count];
    }
    let mut order: Vec<usize> = (0..count).collect();
    order.sort_by(|&a, &b| open_times[b].cmp(&open_times[a]).then_with(|| b.cmp(&a)));
    let effective_max = policy.effective_max_bars();
    let mut mask = vec![false; count];
    for (rank, &index) in order.iter().enumerate() {
        let keep = if rank < policy.min_keep_bars {
            true
        } else {
            let count_ok = match effective_max {
                Some(max) => rank < max,
                None => true,
            };
            count_ok && policy.should_keep_by_age(open_times[index], now_ms)
        };
        mask[index] = keep;
    }
    mask
}

/// Plan a prune for `open_times` under `policy` at `now_ms`.
pub fn plan_prune(open_times: &[i64], now_ms: i64, policy: &RetentionPolicy15m) -> PrunePlan {
    let mask = retain_mask(open_times, now_ms, policy);
    let mut keep_indices = Vec::new();
    let mut prune_indices = Vec::new();
    for (index, &keep) in mask.iter().enumerate() {
        if keep {
            keep_indices.push(index);
        } else {
            prune_indices.push(index);
        }
    }
    PrunePlan {
        keep_indices,
        prune_indices,
        cutoff_ms: policy.cutoff_ms(now_ms),
        effective_max_bars: policy.effective_max_bars(),
    }
}

/// How many leading bars can be dropped from an ascending-sorted series.
///
/// This is the contiguous prefix a store can delete in one range operation;
/// it stops at the first kept bar even if a later bar would be pruned
/// (which cannot happen for a truly sorted series under these rules).
pub fn prefix_prune_count_sorted(
    open_times: &[i64],
    now_ms: i64,
    policy: &RetentionPolicy15m,
) -> usize {
    retain_mask(open_times, now_ms, policy)
        .iter()
        .take_while(|&&keep| !keep)
        .count()
}

/// Apply `policy` to `items` in place, using `open_times` for ranking.
/// Returns how many items were pruned.
///
/// Fails without modifying `items` when the lengths disagree.
pub fn apply_retention<T>(
    items: &mut Vec<T>,
    open_times: &[i64],
    now_ms: i64,
    policy: &RetentionPolicy15m,
) -> Result<usize, RetentionError> {
    if items.len() != open_times.len() {
        return Err(RetentionError::LengthMismatch {
            items: items.len(),
            open_times: open_times.len(),
        });
    }
    let mask = retain_mask(open_times, now_ms, policy);
    let pruned = mask.iter().filter(|&&keep| !keep).count();
    let mut index = 0_usize;
    items.retain(|_| {
        let keep = mask.get(index).copied().unwrap_or(true);
        index = index.saturating_add(1);
        keep
    });
    Ok(pruned)
}

/// When the oldest bar in `open_times` expires under the age rule, if the
/// policy has an age cap and there is at least one bar. Saturating.
pub fn oldest_expiry_ms(open_times: &[i64], policy: &RetentionPolicy15m) -> Option<i64> {
    let max_age_ms = policy.max_age_ms?;
    let oldest = open_times.iter().copied().min()?;
    Some(oldest.saturating_add(max_age_ms))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn times(count: usize) -> Vec<i64> {
        (0..count)
            .map(|index| index as i64 * BAR_INTERVAL_MS)
            .collect()
    }

    #[test]
    fn bar_constants_are_consistent() {
        assert_eq!(BAR_INTERVAL_MS, 900_000);
        assert_eq!(bars_for_days(1), BARS_PER_DAY);
        assert_eq!(bars_for_days(7), BARS_PER_WEEK);
        assert_eq!(bars_for_days(30), BARS_PER_30_DAYS);
        assert_eq!(bars_for_days(365), BARS_PER_YEAR);
        assert_eq!(bars_for_hours(24), BARS_PER_DAY);
        assert_eq!(window_ms_for_bars(BARS_PER_DAY), 24 * 60 * 60 * 1_000);
        let days = days_covered_by_bars(BARS_PER_WEEK);
        assert!((days - 7.0).abs() < 1e-9, "days={days}");
    }

    #[test]
    fn keep_last_n_prunes_oldest_bars() {
        let open_times = times(10);
        let now_ms = 10 * BAR_INTERVAL_MS;
        let plan = plan_prune(&open_times, now_ms, &RetentionPolicy15m::keep_last_n(4));
        assert_eq!(plan.keep_indices, vec![6, 7, 8, 9]);
        assert_eq!(plan.prune_indices, vec![0, 1, 2, 3, 4, 5]);
        assert_eq!(plan.keep_count(), 4);
        assert_eq!(plan.prune_count(), 6);
        assert_eq!(plan.total_count(), 10);
        assert!(!plan.is_noop());
        assert!(plan.keeps(9));
        assert!(plan.prunes(0));
        assert_eq!(
            plan.oldest_kept_open_time(&open_times),
            Some(6 * BAR_INTERVAL_MS)
        );
        assert_eq!(
            plan.newest_kept_open_time(&open_times),
            Some(9 * BAR_INTERVAL_MS)
        );
        assert_eq!(
            prefix_prune_count_sorted(&open_times, now_ms, &RetentionPolicy15m::keep_last_n(4),),
            6
        );
    }

    #[test]
    fn max_age_cutoff_is_inclusive_and_future_bars_kept() {
        let open_times = times(6);
        let now_ms = 5 * BAR_INTERVAL_MS;
        let policy = RetentionPolicy15m::max_age_only(2 * BAR_INTERVAL_MS);
        assert_eq!(policy.cutoff_ms(now_ms), Some(3 * BAR_INTERVAL_MS));
        let plan = plan_prune(&open_times, now_ms, &policy);
        // Bar 3 opens exactly at the cutoff and survives.
        assert_eq!(plan.keep_indices, vec![3, 4, 5]);
        assert!(policy.should_keep_by_age(100 * BAR_INTERVAL_MS, now_ms));
        assert!(!policy.should_keep_by_age(2 * BAR_INTERVAL_MS, now_ms));
    }

    #[test]
    fn min_keep_floor_overrides_count_and_age() {
        let open_times = times(8);
        // "Now" is far in the future, so every bar is past the age cap,
        // and the count cap alone would keep only one bar.
        let now_ms = 1_000 * BAR_INTERVAL_MS;
        let policy = RetentionPolicy15m::new(Some(1), Some(BAR_INTERVAL_MS), 3);
        assert_eq!(policy.effective_max_bars(), Some(3));
        let plan = plan_prune(&open_times, now_ms, &policy);
        assert_eq!(plan.keep_indices, vec![5, 6, 7]);
        assert_eq!(plan.effective_max_bars, Some(3));
    }

    #[test]
    fn count_and_age_rules_are_combined_with_and() {
        let open_times = times(10);
        let now_ms = 9 * BAR_INTERVAL_MS;
        // Count cap keeps newest 8 (indices 2..=9); age cap keeps bars
        // opening at or after index 5. AND leaves indices 5..=9.
        let policy = RetentionPolicy15m::new(Some(8), Some(4 * BAR_INTERVAL_MS), 0);
        let plan = plan_prune(&open_times, now_ms, &policy);
        assert_eq!(plan.keep_indices, vec![5, 6, 7, 8, 9]);
    }

    #[test]
    fn unsorted_input_is_ranked_by_open_time() {
        let open_times = vec![
            3 * BAR_INTERVAL_MS,
            0,
            4 * BAR_INTERVAL_MS,
            BAR_INTERVAL_MS,
            2 * BAR_INTERVAL_MS,
        ];
        let now_ms = 5 * BAR_INTERVAL_MS;
        let mask = retain_mask(&open_times, now_ms, &RetentionPolicy15m::keep_last_n(2));
        assert_eq!(mask, vec![true, false, true, false, false]);
    }

    #[test]
    fn empty_unlimited_and_invalid_policies_keep_everything() {
        let policy = RetentionPolicy15m::standard();
        let empty = plan_prune(&[], 0, &policy);
        assert!(empty.is_empty());
        assert!(empty.is_noop());
        assert_eq!(retain_mask(&[], 0, &policy), Vec::<bool>::new());

        let open_times = times(5);
        let unlimited = plan_prune(&open_times, 0, &RetentionPolicy15m::unlimited());
        assert!(unlimited.is_noop());
        assert_eq!(unlimited.keep_count(), 5);

        // Invalid policies fail safe: nothing is pruned.
        let bad_age = RetentionPolicy15m::max_age_only(0);
        assert_eq!(
            bad_age.validate(),
            Err(RetentionError::NonPositiveMaxAge { max_age_ms: 0 })
        );
        assert!(plan_prune(&open_times, 0, &bad_age).is_noop());

        let bad_count = RetentionPolicy15m::keep_last_n(0);
        assert_eq!(
            bad_count.validate(),
            Err(RetentionError::ZeroMaxBarsWithoutFloor)
        );
        assert!(plan_prune(&open_times, 0, &bad_count).is_noop());
    }

    #[test]
    fn apply_retention_prunes_in_place_and_checks_lengths() {
        let open_times = times(6);
        let now_ms = 6 * BAR_INTERVAL_MS;
        let policy = RetentionPolicy15m::keep_last_n(2);
        let mut items: Vec<i64> = open_times.clone();
        let pruned =
            apply_retention(&mut items, &open_times, now_ms, &policy).expect("lengths match");
        assert_eq!(pruned, 4);
        assert_eq!(items, vec![4 * BAR_INTERVAL_MS, 5 * BAR_INTERVAL_MS]);

        let mut short = vec![1_i64, 2];
        let err =
            apply_retention(&mut short, &open_times, now_ms, &policy).expect_err("lengths differ");
        assert_eq!(
            err,
            RetentionError::LengthMismatch {
                items: 2,
                open_times: 6
            }
        );
        assert_eq!(short, vec![1, 2], "items must be untouched on error");
    }

    #[test]
    fn presets_validate_and_cover_expected_spans() {
        for policy in [
            RetentionPolicy15m::standard(),
            RetentionPolicy15m::short_term(),
            RetentionPolicy15m::long_term(),
            RetentionPolicy15m::default(),
        ] {
            assert_eq!(policy.validate(), Ok(()));
            assert!(!policy.is_unlimited());
        }
        assert_eq!(
            RetentionPolicy15m::default(),
            RetentionPolicy15m::standard()
        );
        let standard_days = RetentionPolicy15m::standard()
            .estimated_days_covered()
            .expect("standard policy is capped");
        let expected = DEFAULT_MAX_BARS as f64 / BARS_PER_DAY as f64;
        assert!((standard_days - expected).abs() < 1e-9);
        let year_window = RetentionPolicy15m::long_term()
            .window_ms_for_max_bars()
            .expect("long-term policy is capped");
        assert_eq!(year_window, 365 * 24 * 60 * 60 * 1_000);
        assert_eq!(approx_storage_bytes(1_000, 64), 64_000);
    }

    #[test]
    fn warmup_and_alignment_helpers() {
        assert_eq!(recommended_warmup_bars(MA_FAST_PERIOD, MA_SLOW_PERIOD), 105);
        assert_eq!(recommended_warmup_bars(0, 0), 0);
        assert!(is_aligned_to_15m(0));
        assert!(is_aligned_to_15m(7 * BAR_INTERVAL_MS));
        assert!(!is_aligned_to_15m(BAR_INTERVAL_MS + 1));
        assert_eq!(align_down_to_15m(BAR_INTERVAL_MS + 123), BAR_INTERVAL_MS);
        assert_eq!(align_down_to_15m(-1), -BAR_INTERVAL_MS);
        assert_eq!(align_down_to_15m(i64::MIN), i64::MIN);
    }

    #[test]
    fn expiry_and_extreme_values_do_not_overflow() {
        let open_times = times(4);
        let policy = RetentionPolicy15m::max_age_only(10 * BAR_INTERVAL_MS);
        assert_eq!(
            oldest_expiry_ms(&open_times, &policy),
            Some(10 * BAR_INTERVAL_MS)
        );
        assert_eq!(oldest_expiry_ms(&[], &policy), None);
        assert_eq!(
            oldest_expiry_ms(&open_times, &RetentionPolicy15m::unlimited()),
            None
        );
        assert_eq!(window_ms_for_bars(usize::MAX), i64::MAX);
        assert_eq!(bars_for_days(usize::MAX), usize::MAX);
        assert_eq!(approx_storage_bytes(usize::MAX, 2), usize::MAX);
        let ancient = RetentionPolicy15m::max_age_only(i64::MAX);
        assert_eq!(ancient.cutoff_ms(i64::MIN), Some(i64::MIN));
    }
}
