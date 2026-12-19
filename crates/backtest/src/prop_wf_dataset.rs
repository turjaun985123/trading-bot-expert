//! Property-style gap scans over synthetic walk-forward datasets.
//!
//! Recorded 15-minute candles should arrive on a regular grid; a
//! missing bar inside a train/test window silently changes what a
//! moving average sees, so gaps must be reported, not interpolated
//! over. This standalone module (std only) scans timestamps for
//! gaps, duplicates, and out-of-order bars, and generates synthetic
//! series with known dropped bars to check against ground truth.
//! Invariants: contiguous series have completeness `1.0`; for sorted
//! series `present + missing == expected`; gap counts sum to the
//! report total; duplicates/backwards steps are never gaps; a
//! window is contiguous only if it spans no gap. No claim is made
//! about any real dataset or strategy result.

/// Milliseconds in one 15-minute bar.
pub const BAR_MS_15M: i64 = 900_000;

/// One gap between two consecutive timestamps in a series.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Gap {
    /// Index of the bar immediately before the gap.
    pub after_index: usize,
    /// Timestamp of the bar before the gap.
    pub start_ms: i64,
    /// Timestamp of the bar after the gap.
    pub end_ms: i64,
    /// Number of grid bars missing between the two timestamps.
    pub missing_bars: u64,
}

/// Summary of a gap scan over one timestamp series.
#[derive(Debug, Clone, PartialEq)]
pub struct GapReport {
    /// Number of timestamps scanned, duplicates included.
    pub bars: usize,
    /// Gaps in series order.
    pub gaps: Vec<Gap>,
    /// Total missing grid bars across all gaps.
    pub missing_bars: u64,
    /// Adjacent pairs with identical timestamps.
    pub duplicate_count: usize,
    /// Adjacent pairs where time moved backwards.
    pub out_of_order_count: usize,
    /// Grid bars expected between first and last timestamp.
    pub expected_bars: u64,
    /// `bars / expected_bars`, clamped to `[0, 1]`; `0.0` if empty.
    pub completeness: f64,
}

impl GapReport {
    /// Returns `true` with no gaps, duplicates, or backwards steps.
    pub fn is_contiguous(&self) -> bool {
        self.gaps.is_empty() && self.duplicate_count == 0 && self.out_of_order_count == 0
    }

    /// Returns `true` when timestamps strictly increase throughout.
    pub fn is_strictly_increasing(&self) -> bool {
        self.duplicate_count == 0 && self.out_of_order_count == 0
    }
}

/// Returns missing grid bars between `prev_ms` and `next_ms`.
///
/// `None` for non-positive `bar_ms`; steps of at most one bar miss
/// zero. Larger steps use `ceil(step / bar_ms) - 1`, so any step
/// wider than one bar reports at least one missing bar.
pub fn missing_bars_between(prev_ms: i64, next_ms: i64, bar_ms: i64) -> Option<u64> {
    if bar_ms <= 0 {
        return None;
    }
    let step = i128::from(next_ms) - i128::from(prev_ms);
    let bar = i128::from(bar_ms);
    if step <= bar {
        return Some(0);
    }
    let slots = (step + bar - 1) / bar;
    u64::try_from(slots - 1).ok()
}

/// Grid bars expected from `first_ms` to `last_ms` inclusive
/// (`0` for non-positive `bar_ms` or `last_ms < first_ms`).
pub fn expected_bars(first_ms: i64, last_ms: i64, bar_ms: i64) -> u64 {
    if bar_ms <= 0 || last_ms < first_ms {
        return 0;
    }
    let span = i128::from(last_ms) - i128::from(first_ms);
    let slots = span / i128::from(bar_ms) + 1;
    u64::try_from(slots).unwrap_or(u64::MAX)
}

/// Scans `timestamps` for gaps on a `bar_ms` grid.
///
/// `None` only for non-positive `bar_ms`. An empty series has
/// completeness `0.0` (fail closed, not vacuously complete).
pub fn scan_gaps(timestamps: &[i64], bar_ms: i64) -> Option<GapReport> {
    if bar_ms <= 0 {
        return None;
    }
    let mut gaps = Vec::new();
    let mut missing_bars = 0_u64;
    let mut duplicate_count = 0_usize;
    let mut out_of_order_count = 0_usize;
    for (index, pair) in timestamps.windows(2).enumerate() {
        let (prev_ms, next_ms) = (pair[0], pair[1]);
        if next_ms == prev_ms {
            duplicate_count += 1;
        } else if next_ms < prev_ms {
            out_of_order_count += 1;
        } else if let Some(missing) = missing_bars_between(prev_ms, next_ms, bar_ms) {
            if missing > 0 {
                missing_bars = missing_bars.saturating_add(missing);
                gaps.push(Gap {
                    after_index: index,
                    start_ms: prev_ms,
                    end_ms: next_ms,
                    missing_bars: missing,
                });
            }
        }
    }
    let expected = match (timestamps.first(), timestamps.last()) {
        (Some(&first), Some(&last)) => expected_bars(first, last, bar_ms),
        _ => 0,
    };
    let completeness = if expected == 0 {
        0.0
    } else {
        (timestamps.len() as f64 / expected as f64).clamp(0.0, 1.0)
    };
    Some(GapReport {
        bars: timestamps.len(),
        gaps,
        missing_bars,
        duplicate_count,
        out_of_order_count,
        expected_bars: expected,
        completeness,
    })
}

/// Returns `true` when `timestamps[start..start + len]` is in
/// bounds and internally contiguous — the check a fold needs
/// before trusting a train or test window.
pub fn window_is_contiguous(timestamps: &[i64], start: usize, len: usize, bar_ms: i64) -> bool {
    let end = match start.checked_add(len) {
        Some(end) if end <= timestamps.len() => end,
        _ => return false,
    };
    match scan_gaps(&timestamps[start..end], bar_ms) {
        Some(report) => report.is_contiguous(),
        None => false,
    }
}

/// Builds a synthetic grid series omitting indices in `drop`
/// (out-of-range/repeated drops ignored; empty if `bar_ms <= 0`).
pub fn synthetic_series(start_ms: i64, count: usize, bar_ms: i64, drop: &[usize]) -> Vec<i64> {
    if bar_ms <= 0 {
        return Vec::new();
    }
    let mut series = Vec::with_capacity(count);
    for index in 0..count {
        if drop.contains(&index) {
            continue;
        }
        let offset = i128::from(bar_ms) * index as i128;
        if let Ok(timestamp) = i64::try_from(i128::from(start_ms) + offset) {
            series.push(timestamp);
        }
    }
    series
}

/// Tiny deterministic LCG for reproducible drop patterns only.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Lcg {
    /// Current generator state.
    pub state: u64,
}

impl Lcg {
    /// Creates a generator from `seed` (zero is remapped).
    pub fn new(seed: u64) -> Self {
        let state = if seed == 0 {
            0x9E37_79B9_7F4A_7C15
        } else {
            seed
        };
        Self { state }
    }

    /// Returns the next pseudo-random `u64`.
    pub fn next_u64(&mut self) -> u64 {
        self.state = self
            .state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        self.state
    }
}

/// Builds a series dropping roughly `drop_percent` of bars.
/// First/last bars are never dropped, so `present + missing ==
/// count` must hold. Returns `(series, dropped_count)`.
pub fn seeded_drop_series(
    seed: u64,
    count: usize,
    bar_ms: i64,
    drop_percent: u64,
) -> (Vec<i64>, usize) {
    if bar_ms <= 0 || count == 0 {
        return (Vec::new(), 0);
    }
    let percent = drop_percent.min(100);
    let mut rng = Lcg::new(seed);
    let mut drop = Vec::new();
    for index in 1..count.saturating_sub(1) {
        if rng.next_u64() % 100 < percent {
            drop.push(index);
        }
    }
    let dropped = drop.len();
    (synthetic_series(0, count, bar_ms, &drop), dropped)
}

#[cfg(test)]
mod tests {
    use super::*;

    const EPS: f64 = 1e-9;

    fn scan(timestamps: &[i64]) -> GapReport {
        match scan_gaps(timestamps, BAR_MS_15M) {
            Some(report) => report,
            None => panic!("15m bar width must be accepted"),
        }
    }

    #[test]
    fn contiguous_series_has_no_gaps() {
        let series = synthetic_series(1_700_000_000_000, 96, BAR_MS_15M, &[]);
        let report = scan(&series);
        assert!(report.is_contiguous());
        assert!(report.is_strictly_increasing());
        assert_eq!(report.bars, 96);
        assert_eq!(report.missing_bars, 0);
        assert_eq!(report.expected_bars, 96);
        assert!((report.completeness - 1.0).abs() <= EPS);
    }

    #[test]
    fn single_dropped_bar_is_one_gap() {
        let series = synthetic_series(0, 10, BAR_MS_15M, &[4]);
        let report = scan(&series);
        assert_eq!(report.gaps.len(), 1);
        assert_eq!(report.missing_bars, 1);
        assert_eq!(report.gaps[0].after_index, 3);
        assert_eq!(report.gaps[0].start_ms, 3 * BAR_MS_15M);
        assert_eq!(report.gaps[0].end_ms, 5 * BAR_MS_15M);
        assert_eq!(
            report.bars as u64 + report.missing_bars,
            report.expected_bars
        );
        assert!((report.completeness - 0.9).abs() <= EPS);
    }

    #[test]
    fn consecutive_drops_form_one_wider_gap() {
        let series = synthetic_series(0, 20, BAR_MS_15M, &[5, 6, 7, 12]);
        let report = scan(&series);
        assert_eq!(report.gaps.len(), 2);
        assert_eq!(report.gaps[0].missing_bars, 3);
        assert_eq!(report.gaps[1].missing_bars, 1);
        assert_eq!(report.missing_bars, 4);
        assert_eq!(report.bars, 16);
        assert_eq!(report.expected_bars, 20);
    }

    #[test]
    fn duplicates_and_backwards_steps_are_not_gaps() {
        let b = BAR_MS_15M;
        let report = scan(&[0, b, b, 2 * b, b, 2 * b]);
        assert_eq!(report.duplicate_count, 1);
        assert_eq!(report.out_of_order_count, 1);
        assert!(report.gaps.is_empty());
        assert!(!report.is_contiguous());
        assert!(!report.is_strictly_increasing());
        assert!(report.completeness <= 1.0);
    }

    #[test]
    fn seeded_series_satisfy_accounting_invariants() {
        for seed in 1_u64..=60 {
            let (series, dropped) = seeded_drop_series(seed, 500, BAR_MS_15M, 10);
            let report = scan(&series);
            assert!(report.is_strictly_increasing());
            assert_eq!(report.expected_bars, 500);
            assert_eq!(report.missing_bars, dropped as u64);
            assert_eq!(report.bars + dropped, 500);
            assert_eq!(
                report.bars as u64 + report.missing_bars,
                report.expected_bars
            );
            let summed: u64 = report.gaps.iter().map(|gap| gap.missing_bars).sum();
            assert_eq!(summed, report.missing_bars);
            for gap in &report.gaps {
                assert!(gap.missing_bars >= 1);
                let step = gap.end_ms - gap.start_ms;
                assert_eq!(step, (gap.missing_bars as i64 + 1) * BAR_MS_15M);
            }
            assert!((0.0..=1.0).contains(&report.completeness));
        }
    }

    #[test]
    fn window_contiguity_respects_gap_position() {
        // Gap between index 3 and 4 in the scanned series.
        let series = synthetic_series(0, 12, BAR_MS_15M, &[4]);
        assert!(window_is_contiguous(&series, 0, 4, BAR_MS_15M));
        assert!(window_is_contiguous(&series, 4, 7, BAR_MS_15M));
        assert!(!window_is_contiguous(&series, 2, 4, BAR_MS_15M));
        assert!(!window_is_contiguous(&series, 0, 11, BAR_MS_15M));
        // Out-of-bounds and invalid widths fail closed.
        assert!(!window_is_contiguous(&series, 10, 5, BAR_MS_15M));
        assert!(!window_is_contiguous(&series, 0, 4, 0));
    }

    #[test]
    fn edge_cases_fail_closed() {
        assert_eq!(scan_gaps(&[0, BAR_MS_15M], 0), None);
        assert_eq!(scan_gaps(&[0, BAR_MS_15M], -1), None);
        assert_eq!(missing_bars_between(0, BAR_MS_15M, 0), None);
        let empty = scan(&[]);
        assert_eq!(empty.expected_bars, 0);
        assert!((empty.completeness - 0.0).abs() <= EPS);
        assert!(empty.is_contiguous());
        let single = scan(&[42]);
        assert_eq!(single.expected_bars, 1);
        assert!((single.completeness - 1.0).abs() <= EPS);
        assert!(synthetic_series(0, 5, 0, &[]).is_empty());
    }

    #[test]
    fn irregular_step_still_reports_a_gap() {
        // 1.5 bars wide: not grid-aligned, but a bar is missing.
        let step = BAR_MS_15M + BAR_MS_15M / 2;
        assert_eq!(missing_bars_between(0, step, BAR_MS_15M), Some(1));
        assert_eq!(missing_bars_between(0, BAR_MS_15M, BAR_MS_15M), Some(0));
        assert_eq!(missing_bars_between(BAR_MS_15M, 0, BAR_MS_15M), Some(0));
        let report = scan(&[0, step, step + BAR_MS_15M]);
        assert_eq!(report.gaps.len(), 1);
        assert_eq!(report.missing_bars, 1);
    }
}
