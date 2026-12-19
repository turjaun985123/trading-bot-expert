//! Moving-average crossover event extraction from a close-price series.
//!
//! This module is pure logic: it performs no network or file I/O, holds no
//! credentials, and makes no claim about profitability or predictive
//! accuracy. Given a slice of closing prices (for example the 15-minute
//! BTCUSDT closes used by the first Trading Bot Expert strategy), it
//! computes simple moving averages for a fast and a slow period and reports
//! every bar at which the fast average crosses the slow average.
//!
//! A bullish crossover is recorded at index `i` when the fast average was
//! at or below the slow average at `i - 1` and is strictly above it at `i`.
//! A bearish crossover is the mirror image. Bars where either average is
//! not yet defined (warm-up) or where the underlying closes contain a
//! non-finite value never produce events. Malformed input — empty or short
//! series, a zero period, or a fast period that is not shorter than the
//! slow period — yields an empty event list rather than a panic.

/// Default fast moving-average period for the MA crossover strategy.
pub const DEFAULT_FAST_PERIOD: usize = 9;

/// Default slow moving-average period for the MA crossover strategy.
pub const DEFAULT_SLOW_PERIOD: usize = 21;

/// Direction of a moving-average crossover.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CrossDirection {
    /// The fast average crossed from at-or-below to above the slow average.
    Bullish,
    /// The fast average crossed from at-or-above to below the slow average.
    Bearish,
}

impl CrossDirection {
    /// Returns a short lowercase label: `"bullish"` or `"bearish"`.
    pub fn as_str(&self) -> &'static str {
        match self {
            CrossDirection::Bullish => "bullish",
            CrossDirection::Bearish => "bearish",
        }
    }

    /// Returns the opposite direction.
    pub fn opposite(&self) -> CrossDirection {
        match self {
            CrossDirection::Bullish => CrossDirection::Bearish,
            CrossDirection::Bearish => CrossDirection::Bullish,
        }
    }

    /// Returns `true` when this is a bullish crossover.
    pub fn is_bullish(&self) -> bool {
        matches!(self, CrossDirection::Bullish)
    }

    /// Returns `true` when this is a bearish crossover.
    pub fn is_bearish(&self) -> bool {
        matches!(self, CrossDirection::Bearish)
    }
}

/// One moving-average crossover, located by bar index in the close series.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CrossEvent {
    /// Index of the bar at which the crossover is first observed.
    pub index: usize,
    /// Whether the fast average crossed up or down through the slow one.
    pub direction: CrossDirection,
    /// Closing price at `index`.
    pub close: f64,
    /// Fast moving average at `index`.
    pub fast_ma: f64,
    /// Slow moving average at `index`.
    pub slow_ma: f64,
    /// Fast moving average at `index - 1`.
    pub prev_fast_ma: f64,
    /// Slow moving average at `index - 1`.
    pub prev_slow_ma: f64,
}

impl CrossEvent {
    /// Fast-minus-slow spread at the crossover bar.
    ///
    /// Positive for a bullish crossover, negative for a bearish one.
    pub fn spread(&self) -> f64 {
        self.fast_ma - self.slow_ma
    }

    /// Fast-minus-slow spread on the bar before the crossover.
    pub fn prev_spread(&self) -> f64 {
        self.prev_fast_ma - self.prev_slow_ma
    }

    /// Returns `true` when this event is a bullish crossover.
    pub fn is_bullish(&self) -> bool {
        self.direction.is_bullish()
    }

    /// Returns `true` when this event is a bearish crossover.
    pub fn is_bearish(&self) -> bool {
        self.direction.is_bearish()
    }
}

/// Tallies of crossover events by direction.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CrossCounts {
    /// Number of bullish crossovers.
    pub bullish: usize,
    /// Number of bearish crossovers.
    pub bearish: usize,
}

impl CrossCounts {
    /// Total number of crossover events counted.
    pub fn total(&self) -> usize {
        self.bullish.saturating_add(self.bearish)
    }

    /// Returns `true` when no crossover events were counted.
    pub fn is_empty(&self) -> bool {
        self.total() == 0
    }
}

/// Computes the simple moving average of `closes` for every bar.
///
/// The returned vector has the same length as `closes`. Entry `i` is
/// `Some(mean)` once at least `period` closes are available up to and
/// including `i`, and `None` during warm-up, when `period` is zero, or
/// when any close inside the averaging window is not finite.
pub fn simple_moving_average(closes: &[f64], period: usize) -> Vec<Option<f64>> {
    if period == 0 {
        return vec![None; closes.len()];
    }
    closes
        .iter()
        .enumerate()
        .map(|(index, _close)| {
            let end = index.saturating_add(1);
            if end < period {
                return None;
            }
            let window = &closes[end - period..end];
            if window.iter().all(|value| value.is_finite()) {
                let sum: f64 = window.iter().sum();
                Some(sum / period as f64)
            } else {
                None
            }
        })
        .collect()
}

/// Returns `true` when the period pair can produce crossover events.
///
/// Both periods must be non-zero and the fast period must be strictly
/// shorter than the slow period.
pub fn periods_are_valid(fast_period: usize, slow_period: usize) -> bool {
    fast_period > 0 && slow_period > fast_period
}

/// Computes every MA crossover event in `closes`, in ascending index order.
///
/// Returns an empty vector when the series is empty or too short for both
/// averages to be defined on two consecutive bars, when the period pair is
/// invalid (see [`periods_are_valid`]), or when no crossover occurs.
/// Non-finite closes suppress events on bars whose averaging windows
/// contain them; they never cause a panic.
pub fn crossover_events(closes: &[f64], fast_period: usize, slow_period: usize) -> Vec<CrossEvent> {
    if !periods_are_valid(fast_period, slow_period) || closes.len() < 2 {
        return Vec::new();
    }
    let fast_series = simple_moving_average(closes, fast_period);
    let slow_series = simple_moving_average(closes, slow_period);
    let fast_pairs = fast_series.iter().zip(fast_series.iter().skip(1));
    let slow_pairs = slow_series.iter().zip(slow_series.iter().skip(1));
    let mut events = Vec::new();
    for ((offset, &close), ((&prev_fast, &fast), (&prev_slow, &slow))) in closes
        .iter()
        .skip(1)
        .enumerate()
        .zip(fast_pairs.zip(slow_pairs))
    {
        let (prev_fast_ma, fast_ma, prev_slow_ma, slow_ma) =
            match (prev_fast, fast, prev_slow, slow) {
                (Some(a), Some(b), Some(c), Some(d)) => (a, b, c, d),
                _ => continue,
            };
        if !close.is_finite() {
            continue;
        }
        let prev_spread = prev_fast_ma - prev_slow_ma;
        let spread = fast_ma - slow_ma;
        let direction = if prev_spread <= 0.0 && spread > 0.0 {
            CrossDirection::Bullish
        } else if prev_spread >= 0.0 && spread < 0.0 {
            CrossDirection::Bearish
        } else {
            continue;
        };
        events.push(CrossEvent {
            index: offset.saturating_add(1),
            direction,
            close,
            fast_ma,
            slow_ma,
            prev_fast_ma,
            prev_slow_ma,
        });
    }
    events
}

/// Computes every crossover event using the default 9/21 period pair.
pub fn crossover_events_default(closes: &[f64]) -> Vec<CrossEvent> {
    crossover_events(closes, DEFAULT_FAST_PERIOD, DEFAULT_SLOW_PERIOD)
}

/// Returns only the bullish events from `events`, preserving order.
pub fn bullish_events(events: &[CrossEvent]) -> Vec<CrossEvent> {
    events
        .iter()
        .copied()
        .filter(|event| event.is_bullish())
        .collect()
}

/// Returns only the bearish events from `events`, preserving order.
pub fn bearish_events(events: &[CrossEvent]) -> Vec<CrossEvent> {
    events
        .iter()
        .copied()
        .filter(|event| event.is_bearish())
        .collect()
}

/// Counts crossover events by direction.
pub fn count_events(events: &[CrossEvent]) -> CrossCounts {
    let mut counts = CrossCounts::default();
    for event in events {
        match event.direction {
            CrossDirection::Bullish => {
                counts.bullish = counts.bullish.saturating_add(1);
            }
            CrossDirection::Bearish => {
                counts.bearish = counts.bearish.saturating_add(1);
            }
        }
    }
    counts
}

/// Returns the most recent crossover event, if any occurred.
pub fn last_crossover(
    closes: &[f64],
    fast_period: usize,
    slow_period: usize,
) -> Option<CrossEvent> {
    crossover_events(closes, fast_period, slow_period)
        .into_iter()
        .last()
}

/// Returns the events whose index lies in `start..end` (end exclusive).
///
/// An inverted or empty range yields an empty vector.
pub fn events_in_range(events: &[CrossEvent], start: usize, end: usize) -> Vec<CrossEvent> {
    if start >= end {
        return Vec::new();
    }
    events
        .iter()
        .copied()
        .filter(|event| event.index >= start && event.index < end)
        .collect()
}

/// Returns the indices of all crossover events, in ascending order.
pub fn crossover_indices(closes: &[f64], fast_period: usize, slow_period: usize) -> Vec<usize> {
    crossover_events(closes, fast_period, slow_period)
        .iter()
        .map(|event| event.index)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sma_warms_up_then_averages() {
        let closes = [1.0, 2.0, 3.0, 4.0];
        let sma = simple_moving_average(&closes, 3);
        assert_eq!(sma.len(), 4);
        assert_eq!(sma[0], None);
        assert_eq!(sma[1], None);
        assert!((sma[2].unwrap_or(0.0) - 2.0).abs() < 1e-9);
        assert!((sma[3].unwrap_or(0.0) - 3.0).abs() < 1e-9);
    }

    #[test]
    fn bullish_crossover_reports_index_and_values() {
        let closes = [3.0, 3.0, 3.0, 3.0, 10.0, 10.0];
        let events = crossover_events(&closes, 2, 3);
        assert_eq!(events.len(), 1);
        let event = events[0];
        assert_eq!(event.index, 4);
        assert_eq!(event.direction, CrossDirection::Bullish);
        assert!(event.is_bullish());
        assert!((event.close - 10.0).abs() < 1e-9);
        assert!((event.fast_ma - 6.5).abs() < 1e-9);
        assert!((event.slow_ma - 16.0 / 3.0).abs() < 1e-9);
        assert!(event.spread() > 0.0);
        assert!(event.prev_spread().abs() < 1e-9);
    }

    #[test]
    fn bearish_crossover_reports_index_and_values() {
        let closes = [10.0, 10.0, 10.0, 10.0, 1.0, 1.0];
        let events = crossover_events(&closes, 2, 3);
        assert_eq!(events.len(), 1);
        let event = events[0];
        assert_eq!(event.index, 4);
        assert_eq!(event.direction, CrossDirection::Bearish);
        assert!(event.is_bearish());
        assert!((event.fast_ma - 5.5).abs() < 1e-9);
        assert!((event.slow_ma - 7.0).abs() < 1e-9);
        assert!(event.spread() < 0.0);
    }

    #[test]
    fn alternating_series_produces_alternating_events() {
        let mut closes = vec![10.0; 4];
        closes.extend([1.0; 4]);
        closes.extend([10.0; 4]);
        closes.extend([1.0; 4]);
        let events = crossover_events(&closes, 2, 3);
        assert!(events.len() >= 3);
        for pair in events.windows(2) {
            assert!(pair[0].index < pair[1].index);
            assert_eq!(pair[0].direction.opposite(), pair[1].direction);
        }
        let counts = count_events(&events);
        assert_eq!(counts.total(), events.len());
        assert!(!counts.is_empty());
        assert_eq!(bullish_events(&events).len(), counts.bullish);
        assert_eq!(bearish_events(&events).len(), counts.bearish);
    }

    #[test]
    fn flat_series_has_no_crossovers() {
        let closes = [42.0; 30];
        assert!(crossover_events(&closes, 9, 21).is_empty());
        assert!(crossover_events_default(&closes).is_empty());
        assert_eq!(last_crossover(&closes, 9, 21), None);
    }

    #[test]
    fn default_periods_detect_jump_after_warmup() {
        let mut closes = vec![100.0; 21];
        closes.push(200.0);
        let events = crossover_events_default(&closes);
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].index, 21);
        assert_eq!(events[0].direction, CrossDirection::Bullish);
        assert_eq!(crossover_indices(&closes, 9, 21), vec![21]);
        let last = last_crossover(&closes, 9, 21);
        assert_eq!(last.map(|event| event.index), Some(21));
    }

    #[test]
    fn malformed_input_never_panics_and_yields_no_events() {
        assert!(crossover_events(&[], 9, 21).is_empty());
        assert!(crossover_events(&[1.0], 9, 21).is_empty());
        assert!(crossover_events(&[1.0, 2.0, 3.0], 0, 21).is_empty());
        assert!(crossover_events(&[1.0, 2.0, 3.0], 21, 9).is_empty());
        assert!(crossover_events(&[1.0, 2.0, 3.0], 9, 9).is_empty());
        assert!(!periods_are_valid(0, 21));
        assert!(!periods_are_valid(21, 9));
        assert!(periods_are_valid(9, 21));
        assert_eq!(simple_moving_average(&[1.0, 2.0], 0), vec![None, None]);
        assert!(simple_moving_average(&[], 9).is_empty());
    }

    #[test]
    fn non_finite_closes_suppress_events_in_their_window() {
        let closes = [3.0, 3.0, 3.0, f64::NAN, 10.0, 10.0, 10.0];
        let events = crossover_events(&closes, 2, 3);
        for event in &events {
            assert!(event.close.is_finite());
            assert!(event.fast_ma.is_finite());
            assert!(event.slow_ma.is_finite());
        }
        let sma = simple_moving_average(&closes, 3);
        assert_eq!(sma[3], None);
        assert_eq!(sma[4], None);
        assert_eq!(sma[5], None);
        assert!(sma[6].is_some());
    }

    #[test]
    fn events_in_range_filters_by_index() {
        let mut closes = vec![10.0; 4];
        closes.extend([1.0; 4]);
        closes.extend([10.0; 4]);
        let events = crossover_events(&closes, 2, 3);
        assert!(!events.is_empty());
        let first_index = events[0].index;
        let only_first = events_in_range(&events, 0, first_index.saturating_add(1));
        assert_eq!(only_first.len(), 1);
        assert_eq!(only_first[0].index, first_index);
        assert!(events_in_range(&events, 5, 5).is_empty());
        assert!(events_in_range(&events, 9, 2).is_empty());
        assert_eq!(CrossDirection::Bullish.as_str(), "bullish");
        assert_eq!(CrossDirection::Bearish.as_str(), "bearish");
    }
}
