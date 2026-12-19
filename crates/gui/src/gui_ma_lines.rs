//! Fast/slow moving-average line series aligned to candle indices.
//!
//! Each series holds exactly one point per input candle, in candle order, so
//! a renderer can map a point straight to the candle at the same index.
//! Points inside the warmup window (fewer closes than the period) carry
//! `None` instead of a value: they are gaps the renderer must skip, never
//! zeroes to plot. Windows containing a non-finite close are gaps too, and
//! the line resumes once the bad close leaves the window.
//!
//! The module is pure logic over close prices supplied by the caller; it
//! performs no I/O and knows nothing about where the closes came from.

/// Default fast moving-average period for the MA crossover strategy.
pub const DEFAULT_FAST_PERIOD: usize = 9;

/// Default slow moving-average period for the MA crossover strategy.
pub const DEFAULT_SLOW_PERIOD: usize = 21;

/// Which of the two lines a value or event belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MaKind {
    /// The shorter-period line.
    Fast,
    /// The longer-period line.
    Slow,
}

/// One candle-aligned point of a moving-average line.
///
/// `value` is `None` during warmup and whenever the averaging window
/// contains a non-finite close.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MaPoint {
    /// Index of the candle this point aligns with.
    pub index: usize,
    /// The average at that candle, or `None` for a gap.
    pub value: Option<f64>,
}

impl MaPoint {
    /// Builds a point, treating a non-finite value as a gap.
    pub fn new(index: usize, value: Option<f64>) -> Self {
        Self {
            index,
            value: value.filter(|v| v.is_finite()),
        }
    }

    /// Whether this point has a plottable value.
    pub fn is_defined(&self) -> bool {
        self.value.is_some()
    }
}

/// A point known to have a value, used for drawable line segments.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MaDefinedPoint {
    /// Index of the candle this point aligns with.
    pub index: usize,
    /// The average at that candle.
    pub value: f64,
}

/// A maximal run of consecutive defined points, drawable as one polyline.
///
/// Gaps (warmup or bad data) split a line into segments so the renderer
/// never draws a straight bridge across missing values.
#[derive(Debug, Clone, PartialEq)]
pub struct MaSegment {
    /// The defined points of this run, in candle order.
    pub points: Vec<MaDefinedPoint>,
}

impl MaSegment {
    /// Number of points in the segment.
    pub fn len(&self) -> usize {
        self.points.len()
    }

    /// Whether the segment has no points.
    pub fn is_empty(&self) -> bool {
        self.points.is_empty()
    }

    /// Candle index of the first point, if any.
    pub fn start_index(&self) -> Option<usize> {
        self.points.first().map(|point| point.index)
    }

    /// Candle index of the last point, if any.
    pub fn end_index(&self) -> Option<usize> {
        self.points.last().map(|point| point.index)
    }
}

/// A single simple-moving-average line aligned to candle indices.
#[derive(Debug, Clone, PartialEq)]
pub struct MaLine {
    /// Averaging period in candles; always at least 1 after construction.
    pub period: usize,
    /// One point per candle, in candle order.
    pub points: Vec<MaPoint>,
}

impl MaLine {
    /// Computes the simple moving average of `closes` over `period` candles.
    ///
    /// A period of 0 is treated as 1. The first `period - 1` points are
    /// warmup gaps, as is any point whose window holds a non-finite close.
    /// Empty or short input simply yields gaps; this never panics.
    pub fn from_closes(closes: &[f64], period: usize) -> Self {
        let period = period.max(1);
        let mut points = Vec::with_capacity(closes.len());
        let mut window_sum = 0.0_f64;
        let mut bad_in_window = 0_usize;
        for (index, close) in closes.iter().enumerate() {
            if close.is_finite() {
                window_sum += close;
            } else {
                bad_in_window = bad_in_window.saturating_add(1);
            }
            if index >= period {
                let leaving = closes[index - period];
                if leaving.is_finite() {
                    window_sum -= leaving;
                } else {
                    bad_in_window = bad_in_window.saturating_sub(1);
                }
            }
            let warmed_up = index.saturating_add(1) >= period;
            let value = if warmed_up && bad_in_window == 0 {
                let average = window_sum / period as f64;
                if average.is_finite() {
                    Some(average)
                } else {
                    None
                }
            } else {
                None
            };
            points.push(MaPoint::new(index, value));
        }
        Self { period, points }
    }

    /// Builds a line from precomputed values, one per candle in order.
    ///
    /// Non-finite values become gaps. A period of 0 is treated as 1.
    pub fn from_values(period: usize, values: &[Option<f64>]) -> Self {
        let points = values
            .iter()
            .enumerate()
            .map(|(index, value)| MaPoint::new(index, *value))
            .collect();
        Self {
            period: period.max(1),
            points,
        }
    }

    /// An empty line with the given period (0 treated as 1).
    pub fn empty(period: usize) -> Self {
        Self {
            period: period.max(1),
            points: Vec::new(),
        }
    }

    /// Number of candle-aligned points, gaps included.
    pub fn len(&self) -> usize {
        self.points.len()
    }

    /// Whether the line has no points at all.
    pub fn is_empty(&self) -> bool {
        self.points.is_empty()
    }

    /// Number of leading warmup candles before the first possible value.
    ///
    /// This is `period - 1`, capped at the number of points available.
    pub fn warmup_len(&self) -> usize {
        self.period.saturating_sub(1).min(self.points.len())
    }

    /// The warmup gap as a half-open candle range, if it is non-empty.
    pub fn warmup_range(&self) -> Option<(usize, usize)> {
        let warmup = self.warmup_len();
        if warmup == 0 {
            None
        } else {
            Some((0, warmup))
        }
    }

    /// The value at a candle index, or `None` for a gap or out of range.
    pub fn value_at(&self, index: usize) -> Option<f64> {
        self.points.get(index).and_then(|point| point.value)
    }

    /// Whether the line has a value at a candle index.
    pub fn is_defined_at(&self, index: usize) -> bool {
        self.value_at(index).is_some()
    }

    /// How many points carry a value.
    pub fn defined_count(&self) -> usize {
        self.points
            .iter()
            .filter(|point| point.is_defined())
            .count()
    }

    /// How many points are gaps (warmup or bad data).
    pub fn gap_count(&self) -> usize {
        self.points.len().saturating_sub(self.defined_count())
    }

    /// Candle index of the first defined point, if any.
    pub fn first_defined_index(&self) -> Option<usize> {
        self.points
            .iter()
            .find(|point| point.is_defined())
            .map(|point| point.index)
    }

    /// Candle index of the last defined point, if any.
    pub fn last_defined_index(&self) -> Option<usize> {
        self.points
            .iter()
            .rev()
            .find(|point| point.is_defined())
            .map(|point| point.index)
    }

    /// The most recent defined point, if any.
    pub fn last_defined(&self) -> Option<MaDefinedPoint> {
        self.points.iter().rev().find_map(|point| {
            point.value.map(|value| MaDefinedPoint {
                index: point.index,
                value,
            })
        })
    }

    /// All defined points in candle order, gaps dropped.
    pub fn defined_points(&self) -> Vec<MaDefinedPoint> {
        self.points
            .iter()
            .filter_map(|point| {
                point.value.map(|value| MaDefinedPoint {
                    index: point.index,
                    value,
                })
            })
            .collect()
    }

    /// The line split into drawable runs at every gap.
    pub fn segments(&self) -> Vec<MaSegment> {
        let mut segments: Vec<MaSegment> = Vec::new();
        let mut current: Vec<MaDefinedPoint> = Vec::new();
        for point in &self.points {
            match point.value {
                Some(value) => current.push(MaDefinedPoint {
                    index: point.index,
                    value,
                }),
                None => {
                    if !current.is_empty() {
                        segments.push(MaSegment {
                            points: std::mem::take(&mut current),
                        });
                    }
                }
            }
        }
        if !current.is_empty() {
            segments.push(MaSegment { points: current });
        }
        segments
    }

    /// Smallest and largest defined values, for axis scaling.
    ///
    /// Returns `None` when no point is defined.
    pub fn min_max(&self) -> Option<(f64, f64)> {
        let mut result: Option<(f64, f64)> = None;
        for point in &self.points {
            if let Some(value) = point.value {
                result = Some(match result {
                    Some((min, max)) => (min.min(value), max.max(value)),
                    None => (value, value),
                });
            }
        }
        result
    }
}

/// How the fast line sits relative to the slow line at one candle.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MaRelation {
    /// Fast is above slow.
    FastAbove,
    /// Fast is below slow.
    FastBelow,
    /// Both lines have the same value.
    Equal,
    /// At least one line is still warming up or gapped.
    Unknown,
}

/// Direction of a fast/slow crossover.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CrossDirection {
    /// Fast crossed from below slow to above it.
    Bullish,
    /// Fast crossed from above slow to below it.
    Bearish,
}

/// A detected crossover, located at the first candle on the new side.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MaCross {
    /// Candle index where the fast line reached the new side.
    pub index: usize,
    /// Which way the fast line crossed.
    pub direction: CrossDirection,
    /// Fast-minus-slow spread at the crossover candle.
    pub spread: f64,
}

/// The fast and slow lines together, aligned to the same candles.
#[derive(Debug, Clone, PartialEq)]
pub struct MaLines {
    /// The shorter-period line.
    pub fast: MaLine,
    /// The longer-period line.
    pub slow: MaLine,
    /// Number of candles both lines are aligned to.
    pub candle_count: usize,
}

impl MaLines {
    /// Computes both lines from closes with explicit periods.
    ///
    /// Periods are normalised so `fast` is the shorter one: passing them
    /// swapped (or equal) still yields a fast line that is no slower than
    /// the slow line. A period of 0 is treated as 1.
    pub fn from_closes(closes: &[f64], fast_period: usize, slow_period: usize) -> Self {
        let fast_period = fast_period.max(1);
        let slow_period = slow_period.max(1);
        let (fast_period, slow_period) = if fast_period <= slow_period {
            (fast_period, slow_period)
        } else {
            (slow_period, fast_period)
        };
        Self {
            fast: MaLine::from_closes(closes, fast_period),
            slow: MaLine::from_closes(closes, slow_period),
            candle_count: closes.len(),
        }
    }

    /// Computes both lines with the default 9/21 periods.
    pub fn from_closes_default(closes: &[f64]) -> Self {
        Self::from_closes(closes, DEFAULT_FAST_PERIOD, DEFAULT_SLOW_PERIOD)
    }

    /// Both lines empty, with the default periods.
    pub fn empty() -> Self {
        Self {
            fast: MaLine::empty(DEFAULT_FAST_PERIOD),
            slow: MaLine::empty(DEFAULT_SLOW_PERIOD),
            candle_count: 0,
        }
    }

    /// Whether there are no candles at all.
    pub fn is_empty(&self) -> bool {
        self.candle_count == 0
    }

    /// The line for a kind.
    pub fn line(&self, kind: MaKind) -> &MaLine {
        match kind {
            MaKind::Fast => &self.fast,
            MaKind::Slow => &self.slow,
        }
    }

    /// Whether both lines have values at a candle index.
    pub fn both_defined_at(&self, index: usize) -> bool {
        self.fast.is_defined_at(index) && self.slow.is_defined_at(index)
    }

    /// First candle index where both lines are defined, if any.
    ///
    /// With clean data this is `slow_period - 1`: the slow warmup decides
    /// when crossover logic can start.
    pub fn first_both_defined_index(&self) -> Option<usize> {
        (0..self.candle_count).find(|index| self.both_defined_at(*index))
    }

    /// Fast-minus-slow spread at a candle, if both lines are defined.
    pub fn spread_at(&self, index: usize) -> Option<f64> {
        let fast = self.fast.value_at(index)?;
        let slow = self.slow.value_at(index)?;
        let spread = fast - slow;
        if spread.is_finite() {
            Some(spread)
        } else {
            None
        }
    }

    /// How the fast line sits relative to the slow line at a candle.
    pub fn relation_at(&self, index: usize) -> MaRelation {
        match self.spread_at(index) {
            Some(spread) if spread > 0.0 => MaRelation::FastAbove,
            Some(spread) if spread < 0.0 => MaRelation::FastBelow,
            Some(_) => MaRelation::Equal,
            None => MaRelation::Unknown,
        }
    }

    /// Relation at the most recent candle.
    pub fn latest_relation(&self) -> MaRelation {
        if self.candle_count == 0 {
            MaRelation::Unknown
        } else {
            self.relation_at(self.candle_count - 1)
        }
    }

    /// Every crossover in candle order.
    ///
    /// A cross is reported at the first candle where the spread takes the
    /// opposite sign from the last non-zero spread. Candles where the lines
    /// are exactly equal do not break the sequence, but a gap in either
    /// line resets it, so no cross is invented across missing data.
    pub fn crosses(&self) -> Vec<MaCross> {
        let mut crosses = Vec::new();
        let mut last_positive: Option<bool> = None;
        for index in 0..self.candle_count {
            let spread = match self.spread_at(index) {
                Some(spread) => spread,
                None => {
                    last_positive = None;
                    continue;
                }
            };
            if spread == 0.0 {
                continue;
            }
            let positive = spread > 0.0;
            if matches!(last_positive, Some(previous) if previous != positive) {
                crosses.push(MaCross {
                    index,
                    direction: if positive {
                        CrossDirection::Bullish
                    } else {
                        CrossDirection::Bearish
                    },
                    spread,
                });
            }
            last_positive = Some(positive);
        }
        crosses
    }

    /// The most recent crossover, if any has occurred.
    pub fn latest_cross(&self) -> Option<MaCross> {
        self.crosses().into_iter().last()
    }

    /// Combined smallest and largest defined values across both lines.
    ///
    /// Returns `None` when neither line has a defined point.
    pub fn min_max(&self) -> Option<(f64, f64)> {
        match (self.fast.min_max(), self.slow.min_max()) {
            (Some((fast_min, fast_max)), Some((slow_min, slow_max))) => {
                Some((fast_min.min(slow_min), fast_max.max(slow_max)))
            }
            (Some(range), None) => Some(range),
            (None, Some(range)) => Some(range),
            (None, None) => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_close(actual: Option<f64>, expected: f64) {
        let value = actual.expect("expected a defined value");
        assert!(
            (value - expected).abs() < 1e-9,
            "expected {expected}, got {value}"
        );
    }

    fn rising_closes(count: usize) -> Vec<f64> {
        (1..=count).map(|value| value as f64).collect()
    }

    #[test]
    fn default_lines_align_to_candles_with_warmup_gaps() {
        let closes = rising_closes(25);
        let lines = MaLines::from_closes_default(&closes);

        assert_eq!(lines.candle_count, 25);
        assert_eq!(lines.fast.period, DEFAULT_FAST_PERIOD);
        assert_eq!(lines.slow.period, DEFAULT_SLOW_PERIOD);
        assert_eq!(lines.fast.len(), 25);
        assert_eq!(lines.slow.len(), 25);

        // Fast warms up for 8 candles, slow for 20.
        assert_eq!(lines.fast.warmup_len(), 8);
        assert_eq!(lines.fast.warmup_range(), Some((0, 8)));
        assert_eq!(lines.slow.warmup_range(), Some((0, 20)));
        assert_eq!(lines.fast.value_at(7), None);
        assert_eq!(lines.slow.value_at(19), None);
        assert_eq!(lines.fast.first_defined_index(), Some(8));
        assert_eq!(lines.slow.first_defined_index(), Some(20));
        assert_eq!(lines.first_both_defined_index(), Some(20));

        // Mean of 1..=9 is 5; mean of 1..=21 is 11.
        assert_close(lines.fast.value_at(8), 5.0);
        assert_close(lines.slow.value_at(20), 11.0);
        // Last fast window is 17..=25 (mean 21), slow is 5..=25 (mean 15).
        assert_close(lines.fast.value_at(24), 21.0);
        assert_close(lines.slow.value_at(24), 15.0);
        assert_close(lines.spread_at(24), 6.0);
        assert_eq!(lines.relation_at(24), MaRelation::FastAbove);
        assert_eq!(lines.latest_relation(), MaRelation::FastAbove);
        assert_eq!(lines.relation_at(10), MaRelation::Unknown);
    }

    #[test]
    fn short_and_empty_input_yield_gaps_not_panics() {
        let empty = MaLines::from_closes_default(&[]);
        assert!(empty.is_empty());
        assert_eq!(empty.latest_relation(), MaRelation::Unknown);
        assert_eq!(empty.first_both_defined_index(), None);
        assert!(empty.crosses().is_empty());
        assert_eq!(empty.latest_cross(), None);
        assert_eq!(empty.min_max(), None);

        let short = MaLines::from_closes_default(&[10.0, 11.0, 12.0]);
        assert_eq!(short.candle_count, 3);
        assert_eq!(short.fast.defined_count(), 0);
        assert_eq!(short.fast.gap_count(), 3);
        assert_eq!(short.fast.warmup_len(), 3);
        assert_eq!(short.fast.last_defined(), None);
        assert!(short.fast.segments().is_empty());
        assert_eq!(short.spread_at(2), None);
        assert_eq!(short.spread_at(99), None);
    }

    #[test]
    fn non_finite_closes_gap_the_line_until_they_leave_the_window() {
        let closes = [1.0, 2.0, f64::NAN, 4.0, 5.0, 6.0];
        let line = MaLine::from_closes(&closes, 2);

        assert_close(line.value_at(1), 1.5);
        assert_eq!(line.value_at(2), None);
        assert_eq!(line.value_at(3), None);
        assert_close(line.value_at(4), 4.5);
        assert_close(line.value_at(5), 5.5);
        assert_eq!(line.defined_count(), 3);

        let segments = line.segments();
        assert_eq!(segments.len(), 2);
        assert_eq!(segments[0].len(), 1);
        assert_eq!(segments[0].start_index(), Some(1));
        assert_eq!(segments[1].len(), 2);
        assert_eq!(segments[1].start_index(), Some(4));
        assert_eq!(segments[1].end_index(), Some(5));
    }

    #[test]
    fn segments_split_at_gaps_and_keep_candle_indices() {
        let line = MaLine::from_values(
            2,
            &[
                None,
                Some(1.0),
                Some(2.0),
                None,
                Some(f64::INFINITY),
                Some(3.0),
            ],
        );

        let segments = line.segments();
        assert_eq!(segments.len(), 2);
        assert_eq!(segments[0].start_index(), Some(1));
        assert_eq!(segments[0].end_index(), Some(2));
        assert_eq!(segments[1].start_index(), Some(5));
        assert_eq!(line.defined_points().len(), 3);
        assert_eq!(line.last_defined_index(), Some(5));

        let (min, max) = line.min_max().expect("defined values exist");
        assert!((min - 1.0).abs() < 1e-9);
        assert!((max - 3.0).abs() < 1e-9);
    }

    #[test]
    fn bullish_and_bearish_crosses_are_detected_in_order() {
        // Fast (2) starts below slow (3), jumps above, then falls back.
        let closes = [10.0, 9.0, 8.0, 7.0, 20.0, 21.0, 5.0, 4.0];
        let lines = MaLines::from_closes(&closes, 2, 3);

        assert_eq!(lines.relation_at(3), MaRelation::FastBelow);
        let crosses = lines.crosses();
        assert_eq!(crosses.len(), 2);
        assert_eq!(crosses[0].index, 4);
        assert_eq!(crosses[0].direction, CrossDirection::Bullish);
        assert!(crosses[0].spread > 0.0);
        assert_eq!(crosses[1].direction, CrossDirection::Bearish);
        assert!(crosses[1].spread < 0.0);
        assert_eq!(lines.latest_cross(), crosses.last().copied());
    }

    #[test]
    fn periods_are_normalised_and_zero_means_one() {
        let closes = rising_closes(25);
        let swapped = MaLines::from_closes(&closes, 21, 9);
        assert_eq!(swapped.fast.period, 9);
        assert_eq!(swapped.slow.period, 21);
        assert_eq!(swapped.line(MaKind::Fast).period, 9);
        assert_eq!(swapped.line(MaKind::Slow).period, 21);

        let raw = MaLine::from_closes(&[3.0, 4.0], 0);
        assert_eq!(raw.period, 1);
        assert_eq!(raw.warmup_len(), 0);
        assert_eq!(raw.warmup_range(), None);
        assert_close(raw.value_at(0), 3.0);
        assert_close(raw.value_at(1), 4.0);
    }

    #[test]
    fn flat_closes_give_equal_relation_and_no_crosses() {
        let closes = [7.0; 30];
        let lines = MaLines::from_closes_default(&closes);

        assert_close(lines.spread_at(29), 0.0);
        assert_eq!(lines.latest_relation(), MaRelation::Equal);
        assert!(lines.crosses().is_empty());

        let (min, max) = lines.min_max().expect("defined values exist");
        assert!((min - 7.0).abs() < 1e-9);
        assert!((max - 7.0).abs() < 1e-9);
    }
}
