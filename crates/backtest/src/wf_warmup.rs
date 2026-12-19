//! Warmup accounting for the slow moving average in walk-forward folds.
//!
//! An SMA of period `p` first has a value at 0-based index `p - 1`
//! (after `p` closed bars). A crossover needs one bar more — it compares
//! fast/slow at the current and previous closes — so the first crossover
//! signal is at index `p` (the slow period; fast is never binding), and
//! with closed-bar signals / next-open fills its earliest fill is bar
//! `p + 1`. Bars consumed by warmup inside a train window cannot be
//! scored unless earlier bars serve as pre-roll; a test window may
//! borrow the preceding train tail as pre-roll (strictly past data, not
//! look-ahead) while trades/metrics count only from the test start.
//! Index arithmetic only: no averages, signals, returns, or claims.

use std::fmt;

/// Bars per day for the Step 4 timeframe (15-minute candles).
pub const BARS_PER_DAY_15M: usize = 96;

/// Largest slow period in the default Step 4 grid (`slow = 100`), hence
/// the worst-case warmup any grid pair can require.
pub const MAX_GRID_SLOW: usize = 100;

/// Why a warmup computation was rejected.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WarmupError {
    /// A moving-average period of zero bars is meaningless.
    ZeroPeriod { fast: usize, slow: usize },
    /// A crossover pair requires `fast < slow`.
    FastNotLessThanSlow { fast: usize, slow: usize },
    /// A window with no bars has no usable start.
    EmptyWindow,
}

impl fmt::Display for WarmupError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ZeroPeriod { fast, slow } => {
                write!(f, "MA periods must be non-zero (fast={fast}, slow={slow})")
            }
            Self::FastNotLessThanSlow { fast, slow } => {
                write!(f, "fast period {fast} must be less than slow period {slow}")
            }
            Self::EmptyWindow => write!(f, "window must contain at least one bar"),
        }
    }
}

impl std::error::Error for WarmupError {}

/// Warmup landmarks for one slow period, as 0-based bar indices into a
/// series that starts at index 0 with no earlier history.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct WarmupPlan {
    /// Slow moving-average period, in bars.
    pub slow: usize,
    /// Closed bars before the first slow value: `slow`.
    pub bars_to_first_value: usize,
    /// First bar whose close yields a slow value: `slow - 1`.
    pub first_value_index: usize,
    /// First bar whose close can yield a crossover signal: `slow`.
    pub first_crossover_index: usize,
    /// Earliest next-open fill of that signal: `slow + 1`.
    pub first_fill_index: usize,
}

impl WarmupPlan {
    /// Builds the plan for a slow period, rejecting `slow == 0`.
    pub fn new(slow: usize) -> Result<Self, WarmupError> {
        if slow == 0 {
            return Err(WarmupError::ZeroPeriod { fast: 0, slow });
        }
        Ok(Self {
            slow,
            bars_to_first_value: slow,
            first_value_index: slow - 1,
            first_crossover_index: slow,
            first_fill_index: slow + 1,
        })
    }

    /// Builds the plan for a fast/slow pair. Warmup is governed by the
    /// slow period alone, but the pair is validated so a nonsensical
    /// combination cannot silently produce a plan.
    pub fn for_pair(fast: usize, slow: usize) -> Result<Self, WarmupError> {
        if fast == 0 || slow == 0 {
            return Err(WarmupError::ZeroPeriod { fast, slow });
        }
        if fast >= slow {
            return Err(WarmupError::FastNotLessThanSlow { fast, slow });
        }
        Self::new(slow)
    }

    /// First index at which a signal may be evaluated: the crossover
    /// index when `require_crossover` is set, otherwise the first index
    /// with a slow value (e.g. for a level/trend filter, not a cross).
    pub fn first_usable_index(&self, require_crossover: bool) -> usize {
        if require_crossover {
            self.first_crossover_index
        } else {
            self.first_value_index
        }
    }

    /// Prior bars that must precede a window so its very first bar can
    /// already signal: `slow` for a crossover (the previous close needs
    /// a full slow window ending just before the window), `slow - 1`
    /// for a bare slow value at the first close.
    pub fn pre_roll_bars(&self, require_crossover: bool) -> usize {
        if require_crossover {
            self.slow
        } else {
            self.slow - 1
        }
    }
}

/// Plan for the worst case in the default grid (`slow = 100`): first
/// crossover signal at index 100, earliest fill at bar 101.
pub fn grid_worst_case() -> WarmupPlan {
    WarmupPlan {
        slow: MAX_GRID_SLOW,
        bars_to_first_value: MAX_GRID_SLOW,
        first_value_index: MAX_GRID_SLOW - 1,
        first_crossover_index: MAX_GRID_SLOW,
        first_fill_index: MAX_GRID_SLOW + 1,
    }
}

/// Whether a signal may be evaluated at the close of `index`, assuming
/// the series starts at 0 with no earlier history.
pub fn is_warmed_up(index: usize, slow: usize, require_crossover: bool) -> bool {
    match WarmupPlan::new(slow) {
        Ok(plan) => index >= plan.first_usable_index(require_crossover),
        Err(_) => false,
    }
}

/// Bars still to wait, from `index`, before the first usable signal;
/// zero once warmed up. An invalid `slow` never warms up and yields
/// `usize::MAX` rather than a misleading small number.
pub fn remaining_warmup(index: usize, slow: usize, require_crossover: bool) -> usize {
    match WarmupPlan::new(slow) {
        Ok(plan) => plan
            .first_usable_index(require_crossover)
            .saturating_sub(index),
        Err(_) => usize::MAX,
    }
}

/// Whole days of bars needed to cover the pre-roll for `slow`, rounded
/// up, at `bars_per_day` bars per day. Returns `None` for a zero period
/// or zero `bars_per_day`. At 15 minutes, `slow = 100` needs 2 days of
/// pre-roll (100 bars over 96 bars/day), a useful sanity check when
/// sizing how much recorded history must precede the first fold.
pub fn pre_roll_days_ceil(slow: usize, bars_per_day: usize) -> Option<usize> {
    let plan = WarmupPlan::new(slow).ok()?;
    if bars_per_day == 0 {
        return None;
    }
    let bars = plan.pre_roll_bars(true);
    Some(bars.div_ceil(bars_per_day))
}

/// Warmup assessment for one window `[window_start, window_start +
/// window_len)` of a series indexed from 0.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct WindowWarmup {
    /// First bar index in the window.
    pub window_start: usize,
    /// Number of bars in the window.
    pub window_len: usize,
    /// Prior bars needed for the first bar to signal immediately.
    pub pre_roll_needed: usize,
    /// Prior bars available, capped at `pre_roll_needed`.
    pub pre_roll_available: usize,
    /// Shortfall consumed inside the window before signalling starts.
    pub shortfall: usize,
    /// First signal index: `window_start + shortfall` (may pass the end).
    pub usable_start: usize,
    /// Bars from `usable_start` onward that can signal.
    pub usable_bars: usize,
    /// True when pre-roll covers warmup (e.g. test borrowing train tail).
    pub fully_warmed_at_start: bool,
}

/// Assesses warmup for a window. Bars before `window_start` count as
/// pre-roll (past data only, never look-ahead); any shortfall is
/// consumed from the head of the window itself, reducing `usable_bars`.
pub fn assess_window(
    window_start: usize,
    window_len: usize,
    slow: usize,
    require_crossover: bool,
) -> Result<WindowWarmup, WarmupError> {
    let plan = WarmupPlan::new(slow)?;
    if window_len == 0 {
        return Err(WarmupError::EmptyWindow);
    }
    let pre_roll_needed = plan.pre_roll_bars(require_crossover);
    let pre_roll_available = window_start.min(pre_roll_needed);
    let shortfall = pre_roll_needed - pre_roll_available;
    let usable_start = window_start + shortfall;
    let usable_bars = window_len.saturating_sub(shortfall);
    Ok(WindowWarmup {
        window_start,
        window_len,
        pre_roll_needed,
        pre_roll_available,
        shortfall,
        usable_start,
        usable_bars,
        fully_warmed_at_start: shortfall == 0,
    })
}

/// First usable signal index inside a window starting at `window_start`,
/// or `None` if warmup consumes the whole window. Convenience wrapper
/// over [`assess_window`] for callers that only need the start index.
pub fn usable_start_index(
    window_start: usize,
    window_len: usize,
    slow: usize,
    require_crossover: bool,
) -> Result<Option<usize>, WarmupError> {
    let assessed = assess_window(window_start, window_len, slow, require_crossover)?;
    if assessed.usable_bars == 0 {
        Ok(None)
    } else {
        Ok(Some(assessed.usable_start))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_value_crossover_and_fill_indices() {
        let plan = WarmupPlan::new(100).expect("valid slow");
        assert_eq!(plan.bars_to_first_value, 100);
        assert_eq!(plan.first_value_index, 99);
        assert_eq!(plan.first_crossover_index, 100);
        assert_eq!(plan.first_fill_index, 101);
    }

    #[test]
    fn pair_warmup_governed_by_slow() {
        let plan = WarmupPlan::for_pair(9, 21).expect("valid pair");
        assert_eq!(plan.first_value_index, 20);
        assert_eq!(plan.first_crossover_index, 21);
        assert_eq!(plan.pre_roll_bars(true), 21);
        assert_eq!(plan.pre_roll_bars(false), 20);
    }

    #[test]
    fn invalid_periods_are_rejected() {
        assert_eq!(
            WarmupPlan::new(0),
            Err(WarmupError::ZeroPeriod { fast: 0, slow: 0 })
        );
        assert_eq!(
            WarmupPlan::for_pair(21, 21),
            Err(WarmupError::FastNotLessThanSlow { fast: 21, slow: 21 })
        );
        assert!(WarmupPlan::for_pair(30, 21).is_err());
        assert!(WarmupPlan::for_pair(0, 21).is_err());
    }

    #[test]
    fn warmed_up_and_remaining_agree() {
        assert!(!is_warmed_up(99, 100, true));
        assert!(is_warmed_up(100, 100, true));
        assert!(is_warmed_up(99, 100, false));
        assert_eq!(remaining_warmup(0, 100, true), 100);
        assert_eq!(remaining_warmup(100, 100, true), 0);
        assert_eq!(remaining_warmup(500, 100, true), 0);
        assert!(!is_warmed_up(500, 0, true));
        assert_eq!(remaining_warmup(0, 0, true), usize::MAX);
    }

    #[test]
    fn first_train_window_consumes_warmup_inside() {
        // 30 days at 15m = 2,880 bars, no history before index 0.
        let assessed = assess_window(0, 30 * BARS_PER_DAY_15M, 100, true)
            .expect("valid window");
        assert_eq!(assessed.pre_roll_needed, 100);
        assert_eq!(assessed.pre_roll_available, 0);
        assert_eq!(assessed.shortfall, 100);
        assert_eq!(assessed.usable_start, 100);
        assert_eq!(assessed.usable_bars, 2_880 - 100);
        assert!(!assessed.fully_warmed_at_start);
    }

    #[test]
    fn test_window_borrows_train_tail_as_pre_roll() {
        // 7-day test window right after a 30-day train window.
        let start = 30 * BARS_PER_DAY_15M;
        let assessed =
            assess_window(start, 7 * BARS_PER_DAY_15M, 100, true).expect("valid window");
        assert_eq!(assessed.pre_roll_available, 100);
        assert_eq!(assessed.shortfall, 0);
        assert_eq!(assessed.usable_start, start);
        assert_eq!(assessed.usable_bars, 7 * BARS_PER_DAY_15M);
        assert!(assessed.fully_warmed_at_start);
    }

    #[test]
    fn partial_pre_roll_leaves_partial_shortfall() {
        let assessed = assess_window(40, 672, 100, true).expect("valid window");
        assert_eq!(assessed.pre_roll_available, 40);
        assert_eq!(assessed.shortfall, 60);
        assert_eq!(assessed.usable_start, 100);
        assert_eq!(assessed.usable_bars, 672 - 60);
    }

    #[test]
    fn value_only_warmup_needs_one_bar_less() {
        let assessed = assess_window(0, 672, 100, false).expect("valid window");
        assert_eq!(assessed.pre_roll_needed, 99);
        assert_eq!(assessed.usable_start, 99);
        assert_eq!(assessed.usable_bars, 672 - 99);
    }

    #[test]
    fn window_shorter_than_warmup_has_no_usable_start() {
        let assessed = assess_window(0, 50, 100, true).expect("valid window");
        assert_eq!(assessed.usable_bars, 0);
        assert_eq!(usable_start_index(0, 50, 100, true), Ok(None));
        assert_eq!(usable_start_index(0, 672, 100, true), Ok(Some(100)));
        assert_eq!(
            assess_window(0, 0, 100, true),
            Err(WarmupError::EmptyWindow)
        );
    }

    #[test]
    fn grid_worst_case_and_pre_roll_days() {
        let plan = grid_worst_case();
        assert_eq!(plan.slow, MAX_GRID_SLOW);
        assert_eq!(plan.first_crossover_index, 100);
        assert_eq!(pre_roll_days_ceil(100, BARS_PER_DAY_15M), Some(2));
        assert_eq!(pre_roll_days_ceil(96, BARS_PER_DAY_15M), Some(1));
        assert_eq!(pre_roll_days_ceil(21, BARS_PER_DAY_15M), Some(1));
        assert_eq!(pre_roll_days_ceil(0, BARS_PER_DAY_15M), None);
        assert_eq!(pre_roll_days_ceil(100, 0), None);
    }
}
