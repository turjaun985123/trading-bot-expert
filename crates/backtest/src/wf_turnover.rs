//! Turnover measurement for walk-forward backtests.
//!
//! Turnover describes how much trading a strategy did, not whether it was
//! profitable. It is derived from a per-bar position series (long-only
//! weights in `[0.0, 1.0]`) by summing absolute position changes, or from
//! a bare trade count assuming each side was a full-size entry or exit.
//!
//! Conventions: the strategy starts flat, so the first entry counts as a
//! change; a position open on the last bar is not force-closed. Gross
//! turnover is `sum(|w_t - w_{t-1}|)`; one-way turnover is half of gross,
//! so a full entry plus exit is one unit. Non-finite weights are treated
//! as flat and finite weights are clamped into `[0.0, 1.0]`.
//!
//! Turnover becomes a cost only when multiplied by a per-side cost rate
//! (see [`estimated_cost_fraction`]); low turnover is not evidence of a
//! good strategy, and nothing here measures returns.

/// Smallest absolute position change treated as a real change.
pub const CHANGE_EPSILON: f64 = 1e-12;

/// Bars per day for 15-minute candles: `24 * 4 = 96`.
pub const BARS_PER_DAY_15M: f64 = 96.0;

/// Turnover summary for one position series (e.g. one OOS fold).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TurnoverReport {
    /// Number of bars in the series.
    pub bars: usize,
    /// Bars on which the position changed by more than [`CHANGE_EPSILON`].
    pub position_changes: usize,
    /// Transitions from flat to a positive position.
    pub entries: usize,
    /// Transitions from a positive position back to flat.
    pub exits: usize,
    /// Completed round trips: `min(entries, exits)`.
    pub round_trips: usize,
    /// Sum of absolute position changes, including the initial entry.
    pub gross_turnover: f64,
    /// Half of gross turnover; one full entry + exit equals `1.0`.
    pub one_way_turnover: f64,
    /// Mean position weight over all bars, in `[0.0, 1.0]`.
    pub average_position: f64,
    /// Fraction of bars with a positive position, in `[0.0, 1.0]`.
    pub exposure_fraction: f64,
}

impl TurnoverReport {
    /// Executed sides implied by the series: entries plus exits plus any
    /// partial adjustments between positive weights.
    pub fn trade_sides(&self) -> usize {
        self.position_changes
    }

    /// Position changes per 1,000 bars; `0.0` for an empty series.
    pub fn changes_per_1000_bars(&self) -> f64 {
        if self.bars == 0 {
            0.0
        } else {
            self.position_changes as f64 * 1_000.0 / self.bars as f64
        }
    }

    /// One-way turnover per day at the given bar frequency.
    ///
    /// Returns `0.0` when `bars` is zero or `bars_per_day` is not a
    /// positive finite number.
    pub fn one_way_turnover_per_day(&self, bars_per_day: f64) -> f64 {
        if self.bars == 0 || !bars_per_day.is_finite() || bars_per_day <= 0.0 {
            return 0.0;
        }
        let days = self.bars as f64 / bars_per_day;
        self.one_way_turnover / days
    }

    /// Estimated total trading-cost drag as a fraction of equity, given a
    /// combined fee + slippage cost of `cost_bps_per_side` basis points
    /// charged on each unit of gross turnover.
    pub fn estimated_cost_fraction(&self, cost_bps_per_side: f64) -> f64 {
        estimated_cost_fraction(self.gross_turnover, cost_bps_per_side)
    }
}

/// Sanitizes one weight into the long-only range; non-finite is flat.
fn sanitize(weight: f64) -> f64 {
    if weight.is_finite() {
        weight.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

/// Computes a [`TurnoverReport`] from per-bar long-only position weights.
///
/// The series is assumed to start from flat before the first bar. An empty
/// series yields an all-zero report.
pub fn turnover_from_positions(positions: &[f64]) -> TurnoverReport {
    let mut report = TurnoverReport {
        bars: positions.len(),
        position_changes: 0,
        entries: 0,
        exits: 0,
        round_trips: 0,
        gross_turnover: 0.0,
        one_way_turnover: 0.0,
        average_position: 0.0,
        exposure_fraction: 0.0,
    };
    if positions.is_empty() {
        return report;
    }

    let mut previous = 0.0_f64;
    let mut weight_sum = 0.0_f64;
    let mut exposed_bars = 0_usize;
    for &raw in positions {
        let weight = sanitize(raw);
        let change = (weight - previous).abs();
        if change > CHANGE_EPSILON {
            report.position_changes += 1;
            report.gross_turnover += change;
            if previous <= CHANGE_EPSILON && weight > CHANGE_EPSILON {
                report.entries += 1;
            } else if previous > CHANGE_EPSILON && weight <= CHANGE_EPSILON {
                report.exits += 1;
            }
        }
        weight_sum += weight;
        if weight > CHANGE_EPSILON {
            exposed_bars += 1;
        }
        previous = weight;
    }

    report.round_trips = report.entries.min(report.exits);
    report.one_way_turnover = report.gross_turnover / 2.0;
    report.average_position = weight_sum / positions.len() as f64;
    report.exposure_fraction = exposed_bars as f64 / positions.len() as f64;
    report
}

/// Gross turnover implied by a bare count of executed trade sides.
///
/// Assumes every side moved the full position (a complete entry or exit),
/// so gross turnover equals the side count and one-way turnover is half of
/// it. This overstates turnover for partial adjustments; prefer
/// [`turnover_from_positions`] when the position series is available.
pub fn gross_turnover_from_trade_count(trade_sides: usize) -> f64 {
    trade_sides as f64
}

/// One-way turnover implied by a bare count of executed trade sides.
/// See [`gross_turnover_from_trade_count`] for the full-size assumption.
pub fn one_way_turnover_from_trade_count(trade_sides: usize) -> f64 {
    trade_sides as f64 / 2.0
}

/// Trade sides per day given a side count, a bar count, and the bar
/// frequency. Returns `0.0` for zero bars or an invalid frequency.
pub fn trade_sides_per_day(trade_sides: usize, bars: usize, bars_per_day: f64) -> f64 {
    if bars == 0 || !bars_per_day.is_finite() || bars_per_day <= 0.0 {
        return 0.0;
    }
    trade_sides as f64 * bars_per_day / bars as f64
}

/// Estimated cost drag as a fraction of equity: gross turnover multiplied
/// by the per-side cost in basis points (`1 bp = 0.01%`).
///
/// This is a linear approximation: it ignores compounding and the fact
/// that costs are charged on the equity at the time of each trade. A
/// negative or non-finite cost rate yields `0.0`.
pub fn estimated_cost_fraction(gross_turnover: f64, cost_bps_per_side: f64) -> f64 {
    if !gross_turnover.is_finite()
        || gross_turnover <= 0.0
        || !cost_bps_per_side.is_finite()
        || cost_bps_per_side <= 0.0
    {
        return 0.0;
    }
    gross_turnover * cost_bps_per_side / 10_000.0
}

/// Combines per-fold reports into one aggregate over all folds.
///
/// Counts and turnover are summed; `average_position` and
/// `exposure_fraction` are weighted by each fold's bar count. An empty
/// slice yields an all-zero report.
pub fn aggregate_turnover(reports: &[TurnoverReport]) -> TurnoverReport {
    let mut total = TurnoverReport {
        bars: 0,
        position_changes: 0,
        entries: 0,
        exits: 0,
        round_trips: 0,
        gross_turnover: 0.0,
        one_way_turnover: 0.0,
        average_position: 0.0,
        exposure_fraction: 0.0,
    };
    let mut weighted_position = 0.0_f64;
    let mut weighted_exposure = 0.0_f64;
    for report in reports {
        total.bars += report.bars;
        total.position_changes += report.position_changes;
        total.entries += report.entries;
        total.exits += report.exits;
        total.round_trips += report.round_trips;
        total.gross_turnover += report.gross_turnover;
        weighted_position += report.average_position * report.bars as f64;
        weighted_exposure += report.exposure_fraction * report.bars as f64;
    }
    total.one_way_turnover = total.gross_turnover / 2.0;
    if total.bars > 0 {
        total.average_position = weighted_position / total.bars as f64;
        total.exposure_fraction = weighted_exposure / total.bars as f64;
    }
    total
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approx(actual: f64, expected: f64) {
        assert!(
            (actual - expected).abs() < 1e-9,
            "expected {expected}, got {actual}"
        );
    }

    #[test]
    fn empty_series_is_all_zero() {
        let report = turnover_from_positions(&[]);
        assert_eq!(report.bars, 0);
        assert_eq!(report.position_changes, 0);
        approx(report.gross_turnover, 0.0);
        approx(report.average_position, 0.0);
        approx(report.changes_per_1000_bars(), 0.0);
    }

    #[test]
    fn flat_series_has_no_turnover() {
        let report = turnover_from_positions(&[0.0, 0.0, 0.0, 0.0]);
        assert_eq!(report.entries, 0);
        assert_eq!(report.exits, 0);
        approx(report.gross_turnover, 0.0);
        approx(report.exposure_fraction, 0.0);
    }

    #[test]
    fn one_round_trip_is_one_unit_one_way() {
        let report = turnover_from_positions(&[0.0, 1.0, 1.0, 0.0, 0.0]);
        assert_eq!(report.entries, 1);
        assert_eq!(report.exits, 1);
        assert_eq!(report.round_trips, 1);
        assert_eq!(report.position_changes, 2);
        approx(report.gross_turnover, 2.0);
        approx(report.one_way_turnover, 1.0);
        approx(report.average_position, 0.4);
        approx(report.exposure_fraction, 0.4);
    }

    #[test]
    fn open_position_at_end_is_not_force_closed() {
        let report = turnover_from_positions(&[1.0, 1.0, 1.0]);
        assert_eq!(report.entries, 1);
        assert_eq!(report.exits, 0);
        assert_eq!(report.round_trips, 0);
        approx(report.gross_turnover, 1.0);
        approx(report.exposure_fraction, 1.0);
    }

    #[test]
    fn partial_adjustments_count_toward_gross_but_not_entries() {
        let report = turnover_from_positions(&[0.0, 0.5, 1.0, 0.25, 0.0]);
        assert_eq!(report.entries, 1);
        assert_eq!(report.exits, 1);
        assert_eq!(report.position_changes, 4);
        approx(report.gross_turnover, 0.5 + 0.5 + 0.75 + 0.25);
        approx(report.one_way_turnover, 1.0);
    }

    #[test]
    fn non_finite_and_out_of_range_weights_are_sanitized() {
        let report = turnover_from_positions(&[f64::NAN, 2.0, -1.0, f64::INFINITY]);
        // Sanitized series is [0.0, 1.0, 0.0, 0.0]: one entry, one exit.
        assert_eq!(report.entries, 1);
        assert_eq!(report.exits, 1);
        approx(report.gross_turnover, 2.0);
        assert!(report.average_position.is_finite());
    }

    #[test]
    fn trade_count_helpers_assume_full_size_sides() {
        approx(gross_turnover_from_trade_count(10), 10.0);
        approx(one_way_turnover_from_trade_count(10), 5.0);
        approx(gross_turnover_from_trade_count(0), 0.0);
        // 96 sides over 960 bars at 96 bars/day = 10 days -> 9.6 sides/day.
        approx(trade_sides_per_day(96, 960, BARS_PER_DAY_15M), 9.6);
        approx(trade_sides_per_day(5, 0, BARS_PER_DAY_15M), 0.0);
        approx(trade_sides_per_day(5, 100, 0.0), 0.0);
    }

    #[test]
    fn cost_fraction_scales_with_turnover_and_bps() {
        // Gross 20 at 15 bps/side -> 20 * 0.0015 = 3% of equity.
        approx(estimated_cost_fraction(20.0, 15.0), 0.03);
        approx(estimated_cost_fraction(20.0, 0.0), 0.0);
        approx(estimated_cost_fraction(0.0, 15.0), 0.0);
        approx(estimated_cost_fraction(20.0, -5.0), 0.0);
        approx(estimated_cost_fraction(f64::NAN, 15.0), 0.0);

        let report = turnover_from_positions(&[0.0, 1.0, 0.0]);
        approx(report.estimated_cost_fraction(15.0), 2.0 * 0.0015);
    }

    #[test]
    fn per_day_and_per_1000_bar_rates() {
        // Two round trips across 192 bars (2 days of 15m bars).
        let mut positions = vec![0.0_f64; 192];
        positions[10] = 1.0;
        positions[100] = 1.0;
        let report = turnover_from_positions(&positions);
        assert_eq!(report.round_trips, 2);
        approx(report.one_way_turnover, 2.0);
        approx(report.one_way_turnover_per_day(BARS_PER_DAY_15M), 1.0);
        approx(report.changes_per_1000_bars(), 4.0 * 1_000.0 / 192.0);
        approx(report.one_way_turnover_per_day(f64::NAN), 0.0);
    }

    #[test]
    fn aggregate_sums_folds_and_weights_by_bars() {
        let fold_a = turnover_from_positions(&[0.0, 1.0, 1.0, 0.0]);
        let fold_b = turnover_from_positions(&[1.0, 0.0]);
        let total = aggregate_turnover(&[fold_a, fold_b]);
        assert_eq!(total.bars, 6);
        assert_eq!(total.entries, 2);
        assert_eq!(total.exits, 2);
        assert_eq!(total.round_trips, 2);
        approx(total.gross_turnover, 4.0);
        approx(total.one_way_turnover, 2.0);
        // Exposed bars: 2 of 4 in fold A, 1 of 2 in fold B -> 3 of 6.
        approx(total.exposure_fraction, 0.5);
        approx(total.average_position, 0.5);

        let empty = aggregate_turnover(&[]);
        assert_eq!(empty.bars, 0);
        approx(empty.gross_turnover, 0.0);
    }
}
