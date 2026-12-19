//! Cost drag: the gap between gross and net return in walk-forward tests.
//!
//! Gross return is what a strategy would have earned with zero fees and
//! zero slippage. Net return is what remains after the modelled costs
//! (Step 4 default: 10 bps fee + 5 bps slippage per side). The difference,
//! `gross - net`, is the cost drag. It is a measured accounting quantity
//! from a backtest, not a prediction: a small drag does not imply profit,
//! and a strategy can lose money gross, net, or both.
//!
//! All returns here are fractions, not percents: `0.10` means +10% and
//! `-0.18` means -18%. Drag is likewise a fraction; multiply by 10,000
//! for basis points or by 100 for percentage points.
//!
//! Limits: this module only subtracts two already-computed returns. It
//! does not model fills, funding, spread widening, or market impact, and
//! it cannot tell whether the underlying gross return was itself honest
//! (that is the job of the no-look-ahead and fold-planning modules).

/// Basis points in one whole unit of return (100% = 10,000 bps).
pub const BPS_PER_UNIT: f64 = 10_000.0;

/// Returns `true` when a return value is usable: finite and above -100%.
///
/// A return of exactly `-1.0` (total loss) is accepted as a terminal
/// value; anything below it is impossible for a long-only, unleveraged
/// account and is treated as invalid input.
pub fn is_valid_return(value: f64) -> bool {
    value.is_finite() && value >= -1.0
}

/// Cost drag for one period: `gross_return - net_return`.
///
/// Positive drag means costs reduced the return. Zero means the cost
/// model charged nothing (or there were no trades). Negative drag would
/// mean the net run somehow beat the gross run, which indicates a bug
/// or mismatched inputs rather than a real effect; it is returned as-is
/// so callers can detect it instead of having it silently clamped.
///
/// Returns `None` if either input is not a valid return.
pub fn cost_drag(gross_return: f64, net_return: f64) -> Option<f64> {
    if !is_valid_return(gross_return) || !is_valid_return(net_return) {
        return None;
    }
    Some(gross_return - net_return)
}

/// Cost drag expressed in basis points (1 bp = 0.01 percentage points).
pub fn cost_drag_bps(gross_return: f64, net_return: f64) -> Option<f64> {
    cost_drag(gross_return, net_return).map(|drag| drag * BPS_PER_UNIT)
}

/// Fraction of the gross gain consumed by costs: `drag / gross_return`.
///
/// Only meaningful when the gross return is positive. Returns `None`
/// when `gross_return <= 0.0`, because "share of the gain" has no
/// sensible meaning when there was no gain; use [`cost_drag`] directly
/// in that case. A value above `1.0` means costs turned a gross gain
/// into a net loss.
pub fn drag_share_of_gross(gross_return: f64, net_return: f64) -> Option<f64> {
    if !is_valid_return(gross_return) || gross_return <= 0.0 {
        return None;
    }
    cost_drag(gross_return, net_return).map(|drag| drag / gross_return)
}

/// Fraction of the gross gain retained after costs: `net / gross`.
///
/// Complement of [`drag_share_of_gross`]. Returns `None` when the gross
/// return is not positive. A negative value means costs flipped a gross
/// gain into a net loss.
pub fn net_retention(gross_return: f64, net_return: f64) -> Option<f64> {
    if !is_valid_return(gross_return) || gross_return <= 0.0 {
        return None;
    }
    if !is_valid_return(net_return) {
        return None;
    }
    Some(net_return / gross_return)
}

/// Compounds a slice of per-period returns into one total return.
///
/// Returns `None` for an empty slice or any invalid return. Compounding
/// matters for drag: the drag of compounded gross versus compounded net
/// is generally not the sum of per-period drags, because each period's
/// costs also shrink the capital base for later periods.
pub fn compound_return(returns: &[f64]) -> Option<f64> {
    if returns.is_empty() {
        return None;
    }
    let mut equity = 1.0_f64;
    for &value in returns {
        if !is_valid_return(value) {
            return None;
        }
        equity *= 1.0 + value;
    }
    Some(equity - 1.0)
}

/// Summary of cost drag over one run (a fold, or all folds compounded).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CostDragReport {
    /// Return before fees and slippage, as a fraction.
    pub gross_return: f64,
    /// Return after fees and slippage, as a fraction.
    pub net_return: f64,
    /// `gross_return - net_return`, as a fraction.
    pub drag: f64,
    /// Number of round-trip trades that incurred costs.
    pub trades: usize,
}

impl CostDragReport {
    /// Builds a report from gross/net returns and a trade count.
    ///
    /// Returns `None` if either return is invalid.
    pub fn new(gross_return: f64, net_return: f64, trades: usize) -> Option<Self> {
        let drag = cost_drag(gross_return, net_return)?;
        Some(Self {
            gross_return,
            net_return,
            drag,
            trades,
        })
    }

    /// Builds a report by compounding per-fold gross and net returns.
    ///
    /// Both slices must be non-empty, the same length, and contain only
    /// valid returns. This is the correct way to get total out-of-sample
    /// drag across walk-forward folds: compound each leg first, then
    /// subtract, rather than summing per-fold drags.
    pub fn from_folds(
        gross_folds: &[f64],
        net_folds: &[f64],
        trades: usize,
    ) -> Option<Self> {
        if gross_folds.len() != net_folds.len() {
            return None;
        }
        let gross = compound_return(gross_folds)?;
        let net = compound_return(net_folds)?;
        Self::new(gross, net, trades)
    }

    /// Drag in basis points.
    pub fn drag_bps(&self) -> f64 {
        self.drag * BPS_PER_UNIT
    }

    /// Average drag per round-trip trade, as a fraction.
    ///
    /// Returns `None` when there were no trades; in that case any
    /// non-zero drag points to mismatched gross/net inputs.
    pub fn drag_per_trade(&self) -> Option<f64> {
        if self.trades == 0 {
            return None;
        }
        Some(self.drag / self.trades as f64)
    }

    /// Average drag per side (entry or exit), in basis points.
    ///
    /// A round trip has two sides, so this is half the per-trade drag.
    /// Comparing it with the modelled per-side cost (15 bps by default
    /// in Step 4) is a sanity check, not an identity: compounding and
    /// position sizing make the realised figure differ from the input.
    pub fn drag_per_side_bps(&self) -> Option<f64> {
        self.drag_per_trade()
            .map(|per_trade| per_trade * BPS_PER_UNIT / 2.0)
    }

    /// Share of the gross gain consumed by costs, if gross was positive.
    pub fn drag_share_of_gross(&self) -> Option<f64> {
        drag_share_of_gross(self.gross_return, self.net_return)
    }

    /// `true` when costs turned a gross gain into a net loss.
    pub fn costs_flipped_sign(&self) -> bool {
        self.gross_return > 0.0 && self.net_return < 0.0
    }

    /// `true` when drag is negative, signalling mismatched inputs.
    pub fn has_negative_drag(&self) -> bool {
        self.drag < 0.0
    }
}

/// Extra drag incurred moving from one cost level to a higher one.
///
/// Used by the sensitivity sweep (total cost per side of
/// 0/5/10/15/20 bps): given net returns at two cost levels for the same
/// trades, returns `net_at_lower_cost - net_at_higher_cost`. A negative
/// result would mean higher costs improved the return, which indicates
/// the two runs did not trade identically.
pub fn incremental_drag(net_at_lower_cost: f64, net_at_higher_cost: f64) -> Option<f64> {
    if !is_valid_return(net_at_lower_cost) || !is_valid_return(net_at_higher_cost) {
        return None;
    }
    Some(net_at_lower_cost - net_at_higher_cost)
}

/// Mean per-fold drag across folds, as a fraction.
///
/// This is a descriptive average of `gross - net` per fold. It is not
/// the total drag; use [`CostDragReport::from_folds`] for that, since
/// compounding makes the two differ. Returns `None` for empty or
/// mismatched slices or invalid returns.
pub fn mean_fold_drag(gross_folds: &[f64], net_folds: &[f64]) -> Option<f64> {
    if gross_folds.is_empty() || gross_folds.len() != net_folds.len() {
        return None;
    }
    let mut total = 0.0_f64;
    for (&gross, &net) in gross_folds.iter().zip(net_folds.iter()) {
        total += cost_drag(gross, net)?;
    }
    Some(total / gross_folds.len() as f64)
}

#[cfg(test)]
mod tests {
    use super::*;

    const EPS: f64 = 1e-12;

    fn approx(actual: f64, expected: f64) -> bool {
        (actual - expected).abs() < EPS
    }

    #[test]
    fn drag_is_gross_minus_net() {
        let drag = cost_drag(0.10, 0.07).expect("valid returns");
        assert!(approx(drag, 0.03));
    }

    #[test]
    fn drag_in_bps_scales_by_ten_thousand() {
        // 3 percentage points of drag is 300 bps.
        let bps = cost_drag_bps(0.10, 0.07).expect("valid returns");
        assert!(approx(bps, 300.0));
    }

    #[test]
    fn zero_costs_mean_zero_drag() {
        let drag = cost_drag(-0.18, -0.18).expect("valid returns");
        assert!(approx(drag, 0.0));
    }

    #[test]
    fn drag_applies_to_losing_runs_too() {
        // Gross -15%, net -18%: costs added 3 points of loss.
        let drag = cost_drag(-0.15, -0.18).expect("valid returns");
        assert!(approx(drag, 0.03));
        // Share-of-gross is undefined without a gross gain.
        assert!(drag_share_of_gross(-0.15, -0.18).is_none());
        assert!(net_retention(-0.15, -0.18).is_none());
    }

    #[test]
    fn share_and_retention_are_complements() {
        let share = drag_share_of_gross(0.10, 0.07).expect("positive gross");
        let kept = net_retention(0.10, 0.07).expect("positive gross");
        assert!(approx(share, 0.30));
        assert!(approx(kept, 0.70));
        assert!(approx(share + kept, 1.0));
    }

    #[test]
    fn costs_can_flip_a_gain_into_a_loss() {
        let report = CostDragReport::new(0.01, -0.02, 40).expect("valid returns");
        assert!(report.costs_flipped_sign());
        let share = report.drag_share_of_gross().expect("positive gross");
        assert!(share > 1.0);
        assert!(!report.has_negative_drag());
    }

    #[test]
    fn invalid_inputs_are_rejected() {
        assert!(cost_drag(f64::NAN, 0.0).is_none());
        assert!(cost_drag(0.0, f64::INFINITY).is_none());
        assert!(cost_drag(-1.5, -1.6).is_none());
        assert!(compound_return(&[]).is_none());
        assert!(CostDragReport::from_folds(&[0.1], &[0.1, 0.2], 1).is_none());
        assert!(mean_fold_drag(&[], &[]).is_none());
    }

    #[test]
    fn compounded_drag_is_not_sum_of_fold_drags() {
        let gross = [0.10, 0.10];
        let net = [0.08, 0.08];
        let report = CostDragReport::from_folds(&gross, &net, 20).expect("valid folds");
        // Gross compounds to 21%, net to 16.64%, drag 4.36 points,
        // which exceeds the 4.00 points from summing per-fold drags.
        assert!(approx(report.gross_return, 0.21));
        assert!(approx(report.net_return, 0.1664));
        assert!(approx(report.drag, 0.0436));
        let mean = mean_fold_drag(&gross, &net).expect("valid folds");
        assert!(approx(mean, 0.02));
    }

    #[test]
    fn per_trade_and_per_side_drag() {
        let report = CostDragReport::new(0.10, 0.07, 10).expect("valid returns");
        let per_trade = report.drag_per_trade().expect("trades present");
        assert!(approx(per_trade, 0.003));
        // 0.003 per round trip = 30 bps, i.e. 15 bps per side.
        let per_side = report.drag_per_side_bps().expect("trades present");
        assert!(approx(per_side, 15.0));
        assert!(approx(report.drag_bps(), 300.0));

        let idle = CostDragReport::new(0.0, 0.0, 0).expect("valid returns");
        assert!(idle.drag_per_trade().is_none());
        assert!(idle.drag_per_side_bps().is_none());
    }

    #[test]
    fn incremental_drag_between_cost_levels() {
        // Same trades: net -10% at 5 bps/side, -13% at 15 bps/side.
        let extra = incremental_drag(-0.10, -0.13).expect("valid returns");
        assert!(approx(extra, 0.03));
        assert!(incremental_drag(f64::NAN, 0.0).is_none());
    }

    #[test]
    fn negative_drag_is_reported_not_clamped() {
        let report = CostDragReport::new(0.05, 0.06, 3).expect("valid returns");
        assert!(report.drag < 0.0);
        assert!(report.has_negative_drag());
    }
}
