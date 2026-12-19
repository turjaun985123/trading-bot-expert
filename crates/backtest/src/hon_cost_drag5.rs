//! Cost-drag estimation: trades x round-trip bps versus gross return.
//!
//! Honesty module for Step 5. A strategy's gross (pre-cost) return is not
//! its result: every completed round trip pays fees plus slippage on both
//! sides. This module estimates that drag in basis points (bps, where
//! 1 bp = 0.01%) so a report can state plainly how much of a gross return
//! costs consume, and whether costs alone erase it.
//!
//! Two views are provided:
//!
//! * Additive approximation: `drag_bps = trades * round_trip_bps`, and
//!   `net_bps ~= gross_bps - drag_bps`. Easy to read, slightly overstates
//!   drag when returns compound.
//! * Compounded view: each round trip multiplies equity by
//!   `(1 - round_trip_fraction)`, so
//!   `net = (1 + gross) * (1 - round_trip_fraction)^trades - 1`.
//!   This is the figure to quote; the additive view is for intuition.
//!
//! Limits: this is an estimate, not a fill simulation. It assumes every
//! trade pays the same fee and slippage, ignores partial fills, funding,
//! spread variation, and market impact, and treats the gross return as
//! given. It makes no profitability claim: a positive net estimate here
//! only means costs did not erase the stated gross figure.

/// Basis points in one whole unit (100%).
pub const BPS_PER_UNIT: f64 = 10_000.0;

/// Default fee per side, in bps (Step 5 default).
pub const DEFAULT_FEE_BPS: f64 = 10.0;

/// Default slippage per side, in bps (Step 5 default).
pub const DEFAULT_SLIPPAGE_BPS: f64 = 5.0;

/// Per-side total-cost levels (fee + slippage, bps) for sensitivity runs.
pub const SENSITIVITY_PER_SIDE_BPS: [f64; 5] = [0.0, 5.0, 10.0, 15.0, 20.0];

/// How costs compare with the gross return they are charged against.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DragVerdict {
    /// No trades, or zero per-side cost: there is no drag to report.
    NoDrag,
    /// Gross return is zero or negative; costs only deepen the loss.
    GrossNotPositive,
    /// Drag is positive but under half of the gross return.
    CostsMinor,
    /// Drag consumes at least half, but not all, of the gross return.
    CostsMaterial,
    /// Drag meets or exceeds the gross return: net is zero or negative.
    CostsEraseGross,
}

/// Inputs for one cost-drag estimate.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CostDragInput {
    /// Gross return as a fraction (0.05 means +5%), before costs.
    pub gross_return_fraction: f64,
    /// Number of completed round trips (entry plus exit).
    pub round_trips: u32,
    /// Fee charged on each side, in bps.
    pub fee_bps_per_side: f64,
    /// Slippage assumed on each side, in bps.
    pub slippage_bps_per_side: f64,
}

/// Result of one cost-drag estimate. All `_bps` fields are basis points;
/// all `_fraction` fields are unit fractions (0.05 means 5%).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CostDragEstimate {
    /// Gross return restated in bps.
    pub gross_bps: f64,
    /// Cost of one round trip: `2 * (fee + slippage)` bps.
    pub round_trip_bps: f64,
    /// Additive drag estimate: `round_trips * round_trip_bps`.
    pub drag_bps_additive: f64,
    /// Additive net estimate: `gross_bps - drag_bps_additive`.
    pub net_bps_additive: f64,
    /// Compounded net return fraction after per-trade cost factors.
    pub net_return_fraction_compounded: f64,
    /// Compounded net return restated in bps.
    pub net_bps_compounded: f64,
    /// Gross bps needed just to break even after these costs.
    pub break_even_gross_bps: f64,
    /// Drag as a share of gross (additive), `None` if gross <= 0.
    pub drag_share_of_gross: Option<f64>,
    /// Plain-language comparison of drag against gross.
    pub verdict: DragVerdict,
}

/// One row of a cost-sensitivity sweep at a fixed per-side cost level.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SensitivityRow {
    /// Total cost per side (fee + slippage) for this row, in bps.
    pub per_side_bps: f64,
    /// Additive drag at this cost level, in bps.
    pub drag_bps_additive: f64,
    /// Compounded net return fraction at this cost level.
    pub net_return_fraction_compounded: f64,
    /// Whether the compounded net return is still positive.
    pub net_positive: bool,
}

/// Returns true when a bps cost value is usable: finite and non-negative.
fn valid_bps(value: f64) -> bool {
    value.is_finite() && value >= 0.0
}

/// Cost of one round trip in bps: fee plus slippage, paid on both sides.
///
/// Returns `None` for negative or non-finite inputs.
pub fn round_trip_bps(fee_bps_per_side: f64, slippage_bps_per_side: f64) -> Option<f64> {
    if !valid_bps(fee_bps_per_side) || !valid_bps(slippage_bps_per_side) {
        return None;
    }
    Some(2.0 * (fee_bps_per_side + slippage_bps_per_side))
}

/// Additive drag in bps: `round_trips * round_trip_bps`.
///
/// This is the headline intuition figure. It ignores compounding, so for
/// many trades it modestly overstates the compounded drag.
pub fn drag_bps_additive(round_trips: u32, round_trip_bps: f64) -> Option<f64> {
    if !valid_bps(round_trip_bps) {
        return None;
    }
    Some(f64::from(round_trips) * round_trip_bps)
}

/// Gross return fraction required to break even after `round_trips` trades
/// each costing `round_trip_bps`, under the compounded view.
///
/// Solves `(1 + gross) * (1 - c)^n = 1` for `gross`. Returns `None` when
/// the per-trade cost fraction is at least 1 (equity wiped out per trade),
/// because then no finite gross return breaks even.
pub fn break_even_gross_fraction(round_trips: u32, round_trip_bps: f64) -> Option<f64> {
    if !valid_bps(round_trip_bps) {
        return None;
    }
    let cost_fraction = round_trip_bps / BPS_PER_UNIT;
    if cost_fraction >= 1.0 {
        return None;
    }
    if round_trips == 0 || cost_fraction == 0.0 {
        return Some(0.0);
    }
    let keep = (1.0 - cost_fraction).powf(f64::from(round_trips));
    Some(1.0 / keep - 1.0)
}

/// Maximum whole round trips a gross return can absorb before the
/// compounded net return stops being positive, at a fixed round-trip cost.
///
/// Returns `None` when gross is not positive or inputs are invalid, and
/// `Some(u32::MAX)` when the round-trip cost is zero (unbounded).
pub fn max_round_trips_before_net_nonpositive(
    gross_return_fraction: f64,
    round_trip_bps: f64,
) -> Option<u32> {
    if !gross_return_fraction.is_finite() || gross_return_fraction <= 0.0 {
        return None;
    }
    if !valid_bps(round_trip_bps) {
        return None;
    }
    let cost_fraction = round_trip_bps / BPS_PER_UNIT;
    if cost_fraction == 0.0 {
        return Some(u32::MAX);
    }
    if cost_fraction >= 1.0 {
        return Some(0);
    }
    // Net positive iff n < ln(1 + gross) / -ln(1 - c).
    let limit = (1.0 + gross_return_fraction).ln() / (-(1.0 - cost_fraction).ln());
    if !limit.is_finite() || limit <= 0.0 {
        return Some(0);
    }
    // Largest integer strictly below the limit.
    let n = limit.ceil() - 1.0;
    if n >= f64::from(u32::MAX) {
        Some(u32::MAX)
    } else {
        Some(n.max(0.0) as u32)
    }
}

/// Classifies drag against gross for honest reporting.
///
/// `drag_bps` is the additive drag; classification deliberately uses the
/// simple, slightly conservative additive figure rather than the
/// compounded one, so a borderline result is never flattered.
pub fn classify_drag(gross_bps: f64, drag_bps: f64) -> DragVerdict {
    if !gross_bps.is_finite() || !drag_bps.is_finite() || drag_bps <= 0.0 {
        return DragVerdict::NoDrag;
    }
    if gross_bps <= 0.0 {
        return DragVerdict::GrossNotPositive;
    }
    if drag_bps >= gross_bps {
        DragVerdict::CostsEraseGross
    } else if drag_bps >= 0.5 * gross_bps {
        DragVerdict::CostsMaterial
    } else {
        DragVerdict::CostsMinor
    }
}

/// Estimates cost drag for one strategy result.
///
/// Returns `None` when any input is non-finite, a cost is negative, or
/// the gross return is below -100% (impossible for a long-only,
/// unleveraged result, so treated as a data error rather than clamped).
pub fn estimate_cost_drag(input: &CostDragInput) -> Option<CostDragEstimate> {
    if !input.gross_return_fraction.is_finite() || input.gross_return_fraction < -1.0 {
        return None;
    }
    let rt_bps = round_trip_bps(input.fee_bps_per_side, input.slippage_bps_per_side)?;
    let drag = drag_bps_additive(input.round_trips, rt_bps)?;
    let gross_bps = input.gross_return_fraction * BPS_PER_UNIT;
    let cost_fraction = rt_bps / BPS_PER_UNIT;
    let keep = (1.0 - cost_fraction).powf(f64::from(input.round_trips));
    let net_fraction = (1.0 + input.gross_return_fraction) * keep - 1.0;
    let break_even_bps = break_even_gross_fraction(input.round_trips, rt_bps)
        .map_or(f64::INFINITY, |gross| gross * BPS_PER_UNIT);
    let drag_share_of_gross = if gross_bps > 0.0 {
        Some(drag / gross_bps)
    } else {
        None
    };
    Some(CostDragEstimate {
        gross_bps,
        round_trip_bps: rt_bps,
        drag_bps_additive: drag,
        net_bps_additive: gross_bps - drag,
        net_return_fraction_compounded: net_fraction,
        net_bps_compounded: net_fraction * BPS_PER_UNIT,
        break_even_gross_bps: break_even_bps,
        drag_share_of_gross,
        verdict: classify_drag(gross_bps, drag),
    })
}

/// Sweeps total per-side cost over [`SENSITIVITY_PER_SIDE_BPS`], holding
/// gross return and trade count fixed, so a report can show at which cost
/// level (if any) the net return stops being positive.
///
/// Returns `None` for a non-finite gross return below -100%.
pub fn sensitivity_sweep(
    gross_return_fraction: f64,
    round_trips: u32,
) -> Option<Vec<SensitivityRow>> {
    if !gross_return_fraction.is_finite() || gross_return_fraction < -1.0 {
        return None;
    }
    let rows = SENSITIVITY_PER_SIDE_BPS
        .iter()
        .map(|&per_side_bps| {
            let rt_bps = 2.0 * per_side_bps;
            let keep = (1.0 - rt_bps / BPS_PER_UNIT).powf(f64::from(round_trips));
            let net = (1.0 + gross_return_fraction) * keep - 1.0;
            SensitivityRow {
                per_side_bps,
                drag_bps_additive: f64::from(round_trips) * rt_bps,
                net_return_fraction_compounded: net,
                net_positive: net > 0.0,
            }
        })
        .collect();
    Some(rows)
}

/// One-line honest summary of an estimate, for reports and logs.
///
/// States gross, drag, and compounded net in bps and names the verdict.
/// It never describes a result as profitable; a positive net figure is
/// reported as a number, not a claim about future performance.
pub fn summarize(estimate: &CostDragEstimate, round_trips: u32) -> String {
    let verdict = match estimate.verdict {
        DragVerdict::NoDrag => "no cost drag",
        DragVerdict::GrossNotPositive => "gross not positive; costs deepen the loss",
        DragVerdict::CostsMinor => "costs are a minor share of gross",
        DragVerdict::CostsMaterial => "costs consume at least half of gross",
        DragVerdict::CostsEraseGross => "costs erase the gross return",
    };
    format!(
        "gross {:.1} bps, {} round trips x {:.1} bps = {:.1} bps drag, \
         net {:.1} bps compounded ({})",
        estimate.gross_bps,
        round_trips,
        estimate.round_trip_bps,
        estimate.drag_bps_additive,
        estimate.net_bps_compounded,
        verdict
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(actual: f64, expected: f64) {
        assert!(
            (actual - expected).abs() < 1e-9,
            "expected {expected}, got {actual}"
        );
    }

    fn default_input(gross: f64, round_trips: u32) -> CostDragInput {
        CostDragInput {
            gross_return_fraction: gross,
            round_trips,
            fee_bps_per_side: DEFAULT_FEE_BPS,
            slippage_bps_per_side: DEFAULT_SLIPPAGE_BPS,
        }
    }

    #[test]
    fn round_trip_doubles_per_side_cost() {
        // Step 5 default: 10 bps fee + 5 bps slippage per side = 30 bps.
        close(round_trip_bps(10.0, 5.0).unwrap(), 30.0);
        close(round_trip_bps(0.0, 0.0).unwrap(), 0.0);
        assert!(round_trip_bps(-1.0, 5.0).is_none());
        assert!(round_trip_bps(f64::NAN, 5.0).is_none());
    }

    #[test]
    fn additive_drag_is_trades_times_round_trip() {
        close(drag_bps_additive(100, 30.0).unwrap(), 3_000.0);
        close(drag_bps_additive(0, 30.0).unwrap(), 0.0);
        assert!(drag_bps_additive(10, -30.0).is_none());
    }

    #[test]
    fn estimate_reports_gross_drag_and_net() {
        // +20% gross over 10 trades at 30 bps round trip: 300 bps drag.
        let est = estimate_cost_drag(&default_input(0.20, 10)).unwrap();
        close(est.gross_bps, 2_000.0);
        close(est.drag_bps_additive, 300.0);
        close(est.net_bps_additive, 1_700.0);
        // Compounded: 1.2 * 0.997^10 - 1 = 0.16448...
        close(est.net_return_fraction_compounded, 0.164_482_132_338_700_24);
        close(est.drag_share_of_gross.unwrap(), 0.15);
        assert_eq!(est.verdict, DragVerdict::CostsMinor);
    }

    #[test]
    fn costs_can_erase_a_small_gross_return() {
        // +2% gross over 100 trades at 30 bps: 3000 bps drag vs 200 bps.
        let est = estimate_cost_drag(&default_input(0.02, 100)).unwrap();
        assert_eq!(est.verdict, DragVerdict::CostsEraseGross);
        assert!(est.net_return_fraction_compounded < 0.0);
        close(est.drag_share_of_gross.unwrap(), 15.0);
    }

    #[test]
    fn negative_gross_is_never_flattered_by_costs() {
        let est = estimate_cost_drag(&default_input(-0.05, 20)).unwrap();
        assert_eq!(est.verdict, DragVerdict::GrossNotPositive);
        assert!(est.drag_share_of_gross.is_none());
        assert!(est.net_bps_compounded < est.gross_bps);
    }

    #[test]
    fn zero_trades_means_no_drag() {
        let est = estimate_cost_drag(&default_input(0.10, 0)).unwrap();
        close(est.drag_bps_additive, 0.0);
        close(est.net_return_fraction_compounded, 0.10);
        close(est.break_even_gross_bps, 0.0);
        assert_eq!(est.verdict, DragVerdict::NoDrag);
    }

    #[test]
    fn break_even_gross_actually_breaks_even() {
        let needed = break_even_gross_fraction(50, 30.0).unwrap();
        let est = estimate_cost_drag(&default_input(needed, 50)).unwrap();
        assert!(est.net_return_fraction_compounded.abs() < 1e-9);
        assert!(needed > 0.15);
        assert!(break_even_gross_fraction(5, 10_000.0).is_none());
    }

    #[test]
    fn max_round_trips_boundary_is_tight() {
        // +10% gross at 30 bps per round trip.
        let max = max_round_trips_before_net_nonpositive(0.10, 30.0).unwrap();
        let at_max = estimate_cost_drag(&default_input(0.10, max)).unwrap();
        let past_max = estimate_cost_drag(&default_input(0.10, max + 1)).unwrap();
        assert!(at_max.net_return_fraction_compounded > 0.0);
        assert!(past_max.net_return_fraction_compounded <= 0.0);
        assert_eq!(
            max_round_trips_before_net_nonpositive(0.10, 0.0),
            Some(u32::MAX)
        );
        assert!(max_round_trips_before_net_nonpositive(-0.10, 30.0).is_none());
    }

    #[test]
    fn sensitivity_sweep_is_monotone_and_honest() {
        let rows = sensitivity_sweep(0.05, 40).unwrap();
        assert_eq!(rows.len(), SENSITIVITY_PER_SIDE_BPS.len());
        close(rows[0].drag_bps_additive, 0.0);
        close(rows[0].net_return_fraction_compounded, 0.05);
        for pair in rows.windows(2) {
            assert!(pair[1].drag_bps_additive >= pair[0].drag_bps_additive);
            assert!(
                pair[1].net_return_fraction_compounded <= pair[0].net_return_fraction_compounded
            );
        }
        // At 20 bps per side, 40 trades cost 1600 bps against 500 bps gross.
        assert!(!rows[4].net_positive);
        assert!(sensitivity_sweep(-1.5, 10).is_none());
    }

    #[test]
    fn invalid_inputs_are_rejected_not_clamped() {
        assert!(estimate_cost_drag(&default_input(-1.5, 10)).is_none());
        assert!(estimate_cost_drag(&default_input(f64::INFINITY, 10)).is_none());
        let mut bad = default_input(0.10, 10);
        bad.fee_bps_per_side = -10.0;
        assert!(estimate_cost_drag(&bad).is_none());
    }

    #[test]
    fn summary_names_the_verdict_without_profit_claims() {
        let est = estimate_cost_drag(&default_input(0.02, 100)).unwrap();
        let text = summarize(&est, 100);
        assert!(text.contains("costs erase the gross return"));
        assert!(text.contains("3000.0 bps drag"));
        assert!(!text.contains("profit"));
    }
}
