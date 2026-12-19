//! Breakeven transaction cost for walk-forward out-of-sample (OOS)
//! results, by interpolation over a cost-sensitivity sweep.
//!
//! The Step 4 sweep replays the same folds (train 30d / test 7d /
//! step 7d, parameters selected on train only, long-only, closed-bar
//! signal, next-open fill) at total costs of 0/5/10/15/20 bps per
//! side, yielding one compounded OOS return per level. This module
//! locates where those measured points cross a zero return.
//!
//! The crossing is *linear interpolation between the two adjacent
//! measured points bracketing zero* — an approximation, since the
//! true compounded return is slightly nonlinear in cost and the grid
//! is only 5 bps wide. Nothing is extrapolated: negative even at
//! 0 bps means no non-negative breakeven exists, and positive at the
//! highest swept cost means the breakeven lies above the swept range,
//! not at an invented number. (Measured Step 4 reference: 8 folds,
//! about -18% compounded OOS at the default 15 bps per side — a
//! losing result at default cost. No profit claim is made here.)

/// One measured sweep point: compounded OOS return at a given cost.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CostReturnPoint {
    /// Total fee + slippage per side, in basis points.
    pub cost_bps_per_side: f64,
    /// Compounded OOS return as a fraction (e.g. `-0.18` ≈ -18%).
    pub oos_return: f64,
}

impl CostReturnPoint {
    /// Creates a point from cost per side (bps) and OOS return.
    pub fn new(cost_bps_per_side: f64, oos_return: f64) -> Self {
        Self {
            cost_bps_per_side,
            oos_return,
        }
    }

    /// Whether the cost is finite/non-negative and return is finite.
    pub fn is_valid(&self) -> bool {
        self.cost_bps_per_side.is_finite()
            && self.cost_bps_per_side >= 0.0
            && self.oos_return.is_finite()
    }
}

/// How the measured sweep points relate to a zero OOS return.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BreakevenStatus {
    /// Return crosses/touches zero inside the swept range.
    CrossesWithinRange,
    /// Positive at every swept cost; breakeven is above the range.
    PositiveThroughout,
    /// Negative at every swept cost; no in-range breakeven exists.
    NegativeThroughout,
    /// Fewer than two usable points were supplied.
    InsufficientData,
    /// Non-finite/negative-cost point, or a repeated cost carrying
    /// a different return.
    InvalidData,
}

/// Full result of a breakeven analysis over a sensitivity sweep.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BreakevenReport {
    /// Classification of the sweep relative to zero.
    pub status: BreakevenStatus,
    /// Interpolated breakeven cost (bps/side); `Some` only when the
    /// status is [`BreakevenStatus::CrossesWithinRange`].
    pub breakeven_bps_per_side: Option<f64>,
    /// Measured point just below (or exactly at) the crossing.
    pub bracket_low: Option<CostReturnPoint>,
    /// Measured point just above (or exactly at) the crossing.
    pub bracket_high: Option<CostReturnPoint>,
    /// Sign changes between adjacent points, counting an exact zero
    /// once. Above one, only the first crossing is reported.
    pub crossings: usize,
    /// Whether return never rises as cost rises, as expected when
    /// only the cost assumption changes between sweep levels.
    pub monotonic_nonincreasing: bool,
    /// Number of points analysed (sorted, duplicates removed).
    pub point_count: usize,
}

impl BreakevenReport {
    /// Breakeven minus an assumed cost (bps/side): positive when the
    /// assumed cost is below breakeven. `None` without an in-range
    /// breakeven, or for a non-finite/negative assumed cost.
    pub fn headroom_bps(&self, assumed_cost_bps_per_side: f64) -> Option<f64> {
        if !assumed_cost_bps_per_side.is_finite() || assumed_cost_bps_per_side < 0.0 {
            return None;
        }
        self.breakeven_bps_per_side
            .map(|breakeven| breakeven - assumed_cost_bps_per_side)
    }
}

/// Interpolates the cost where the segment `low`→`high` crosses zero.
///
/// `None` if the points are invalid, share a cost, or do not bracket
/// zero. An exactly-zero endpoint returns its own cost.
pub fn interpolate_zero_crossing(low: CostReturnPoint, high: CostReturnPoint) -> Option<f64> {
    if !low.is_valid() || !high.is_valid() || low.cost_bps_per_side == high.cost_bps_per_side {
        return None;
    }
    if low.oos_return == 0.0 {
        return Some(low.cost_bps_per_side);
    }
    if high.oos_return == 0.0 {
        return Some(high.cost_bps_per_side);
    }
    if (low.oos_return > 0.0) == (high.oos_return > 0.0) {
        return None;
    }
    let fraction = low.oos_return / (low.oos_return - high.oos_return);
    Some(low.cost_bps_per_side + fraction * (high.cost_bps_per_side - low.cost_bps_per_side))
}

/// Analyses a sensitivity sweep for its breakeven cost.
///
/// Points may be in any order; they are sorted by cost and the first
/// (lowest-cost) crossing is reported. No value is extrapolated
/// outside the swept range (see module docs).
pub fn analyze_breakeven(points: &[CostReturnPoint]) -> BreakevenReport {
    let empty = |status: BreakevenStatus| BreakevenReport {
        status,
        breakeven_bps_per_side: None,
        bracket_low: None,
        bracket_high: None,
        crossings: 0,
        monotonic_nonincreasing: true,
        point_count: points.len(),
    };
    if points.len() < 2 {
        return empty(BreakevenStatus::InsufficientData);
    }
    if points.iter().any(|point| !point.is_valid()) {
        return empty(BreakevenStatus::InvalidData);
    }
    let mut sorted = points.to_vec();
    sorted.sort_by(|a, b| a.cost_bps_per_side.total_cmp(&b.cost_bps_per_side));

    // A repeated cost is harmless only if it repeats the same return.
    let mut deduped: Vec<CostReturnPoint> = Vec::with_capacity(sorted.len());
    for point in sorted {
        match deduped.last() {
            Some(prev) if prev.cost_bps_per_side == point.cost_bps_per_side => {
                if prev.oos_return != point.oos_return {
                    return empty(BreakevenStatus::InvalidData);
                }
            }
            _ => deduped.push(point),
        }
    }
    if deduped.len() < 2 {
        return empty(BreakevenStatus::InsufficientData);
    }
    let monotonic_nonincreasing = deduped
        .windows(2)
        .all(|pair| pair[1].oos_return <= pair[0].oos_return);

    let mut crossings = 0usize;
    let mut first: Option<(f64, CostReturnPoint, CostReturnPoint)> = None;
    for (index, pair) in deduped.windows(2).enumerate() {
        // An interior exact zero was counted as the previous
        // segment's endpoint; do not count it again.
        if index > 0 && pair[0].oos_return == 0.0 {
            continue;
        }
        if let Some(cost) = interpolate_zero_crossing(pair[0], pair[1]) {
            crossings += 1;
            if first.is_none() {
                first = Some((cost, pair[0], pair[1]));
            }
        }
    }

    match first {
        Some((breakeven, low, high)) => BreakevenReport {
            status: BreakevenStatus::CrossesWithinRange,
            breakeven_bps_per_side: Some(breakeven),
            bracket_low: Some(low),
            bracket_high: Some(high),
            crossings,
            monotonic_nonincreasing,
            point_count: deduped.len(),
        },
        None => BreakevenReport {
            // No crossing and no exact zero: all points share a sign.
            status: if deduped[0].oos_return > 0.0 {
                BreakevenStatus::PositiveThroughout
            } else {
                BreakevenStatus::NegativeThroughout
            },
            breakeven_bps_per_side: None,
            bracket_low: None,
            bracket_high: None,
            crossings,
            monotonic_nonincreasing,
            point_count: deduped.len(),
        },
    }
}

/// Only the interpolated breakeven cost (bps/side), or `None` when
/// the sweep does not cross zero within its measured range.
pub fn breakeven_cost_bps(points: &[CostReturnPoint]) -> Option<f64> {
    analyze_breakeven(points).breakeven_bps_per_side
}

/// Zips parallel cost/return slices into sweep points. Mismatched
/// lengths yield an empty vector (visible as insufficient data)
/// rather than silently pairing a return with the wrong cost.
pub fn sensitivity_points(costs_bps_per_side: &[f64], oos_returns: &[f64]) -> Vec<CostReturnPoint> {
    if costs_bps_per_side.len() != oos_returns.len() {
        return Vec::new();
    }
    costs_bps_per_side
        .iter()
        .zip(oos_returns.iter())
        .map(|(cost, ret)| CostReturnPoint::new(*cost, *ret))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const EPS: f64 = 1e-12;

    fn assert_close(actual: f64, expected: f64) {
        assert!(
            (actual - expected).abs() < EPS,
            "expected {expected}, got {actual}"
        );
    }

    fn point(cost: f64, ret: f64) -> CostReturnPoint {
        CostReturnPoint::new(cost, ret)
    }

    #[test]
    fn interpolates_crossing_between_bracketing_points() {
        // +2% at 10 bps, -2% at 20 bps: zero halfway, at 15 bps.
        let points = [point(10.0, 0.02), point(20.0, -0.02)];
        assert_close(breakeven_cost_bps(&points).expect("crossing"), 15.0);
        // +3% at 0 bps, -1% at 20 bps: zero 3/4 across, at 15 bps.
        let points = [point(0.0, 0.03), point(20.0, -0.01)];
        assert_close(breakeven_cost_bps(&points).expect("crossing"), 15.0);
    }

    #[test]
    fn sweep_crossing_uses_only_the_bracketing_segment() {
        // 0/5/10/15/20 grid; zero between 5 and 10 bps:
        // 5 + (0.01 / 0.04) * 5 = 6.25 bps.
        let points = sensitivity_points(
            &[0.0, 5.0, 10.0, 15.0, 20.0],
            &[0.05, 0.01, -0.03, -0.07, -0.11],
        );
        let report = analyze_breakeven(&points);
        assert_eq!(report.status, BreakevenStatus::CrossesWithinRange);
        assert_close(report.breakeven_bps_per_side.expect("crossing"), 6.25);
        assert_eq!(report.bracket_low, Some(point(5.0, 0.01)));
        assert_eq!(report.bracket_high, Some(point(10.0, -0.03)));
        assert_eq!(report.crossings, 1);
        assert!(report.monotonic_nonincreasing);
        assert_eq!(report.point_count, 5);
        // Default 15 bps sits 8.75 bps above this breakeven.
        assert_close(report.headroom_bps(15.0).expect("headroom"), -8.75);
    }

    #[test]
    fn negative_throughout_has_no_breakeven() {
        // Losing even at zero cost: nothing is extrapolated below 0.
        let points = sensitivity_points(
            &[0.0, 5.0, 10.0, 15.0, 20.0],
            &[-0.10, -0.13, -0.16, -0.18, -0.21],
        );
        let report = analyze_breakeven(&points);
        assert_eq!(report.status, BreakevenStatus::NegativeThroughout);
        assert_eq!(report.breakeven_bps_per_side, None);
        assert_eq!(report.headroom_bps(15.0), None);
    }

    #[test]
    fn positive_throughout_is_not_extrapolated() {
        let points = [point(0.0, 0.20), point(15.0, 0.08), point(20.0, 0.04)];
        let report = analyze_breakeven(&points);
        assert_eq!(report.status, BreakevenStatus::PositiveThroughout);
        assert_eq!(report.breakeven_bps_per_side, None);
        assert_eq!(report.crossings, 0);
    }

    #[test]
    fn exact_zero_point_is_the_breakeven_counted_once() {
        let points = [point(0.0, 0.04), point(10.0, 0.0), point(20.0, -0.04)];
        let report = analyze_breakeven(&points);
        assert_eq!(report.status, BreakevenStatus::CrossesWithinRange);
        assert_close(report.breakeven_bps_per_side.expect("crossing"), 10.0);
        assert_eq!(report.crossings, 1);
    }

    #[test]
    fn unsorted_and_duplicate_points_are_normalised() {
        let points = [point(20.0, -0.02), point(0.0, 0.06), point(10.0, 0.02)];
        assert_close(breakeven_cost_bps(&points).expect("crossing"), 15.0);
        let points = [point(0.0, 0.02), point(0.0, 0.02), point(20.0, -0.02)];
        let report = analyze_breakeven(&points);
        assert_close(report.breakeven_bps_per_side.expect("crossing"), 10.0);
        assert_eq!(report.point_count, 2);
    }

    #[test]
    fn non_monotonic_sweep_reports_first_crossing() {
        let points = [point(0.0, 0.02), point(10.0, -0.02), point(20.0, 0.02)];
        let report = analyze_breakeven(&points);
        assert_close(report.breakeven_bps_per_side.expect("crossing"), 5.0);
        assert_eq!(report.crossings, 2);
        assert!(!report.monotonic_nonincreasing);
    }

    #[test]
    fn insufficient_and_invalid_data_are_rejected() {
        assert_eq!(
            analyze_breakeven(&[]).status,
            BreakevenStatus::InsufficientData
        );
        let one = [point(15.0, -0.18)];
        assert_eq!(
            analyze_breakeven(&one).status,
            BreakevenStatus::InsufficientData
        );
        for bad in [
            [point(0.0, 0.01), point(10.0, f64::NAN)],
            [point(-5.0, 0.01), point(10.0, -0.01)],
            [point(0.0, 0.01), point(f64::INFINITY, -0.01)],
            [point(10.0, 0.01), point(10.0, -0.01)], // conflicting duplicate
        ] {
            let report = analyze_breakeven(&bad);
            assert_eq!(report.status, BreakevenStatus::InvalidData);
            assert_eq!(report.breakeven_bps_per_side, None);
        }
        assert!(sensitivity_points(&[0.0, 5.0], &[0.01]).is_empty());
    }

    #[test]
    fn segment_interpolation_edge_cases() {
        // Same sign, or same cost: no crossing on the segment.
        assert_eq!(
            interpolate_zero_crossing(point(0.0, 0.01), point(10.0, 0.02)),
            None
        );
        assert_eq!(
            interpolate_zero_crossing(point(10.0, 0.01), point(10.0, -0.01)),
            None
        );
        // Exact-zero endpoint returns its own cost.
        let cost = interpolate_zero_crossing(point(5.0, 0.0), point(10.0, -0.01));
        assert_close(cost.expect("crossing"), 5.0);
        // Headroom rejects a nonsensical assumed cost.
        let report = analyze_breakeven(&[point(0.0, 0.02), point(20.0, -0.02)]);
        assert_eq!(report.headroom_bps(-1.0), None);
        assert_eq!(report.headroom_bps(f64::NAN), None);
    }
}
