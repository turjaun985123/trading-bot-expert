//! Total and per-fold return metrics from equity points.
//!
//! Each walk-forward fold selects parameters on train data only, then
//! is measured on the following out-of-sample (OOS) test window. This
//! module turns one window's equity curve, or many folds' curves, into
//! return figures: [`total_return`] for one curve, [`per_fold_returns`]
//! per fold, [`compounded_return`] to chain folds into one OOS total,
//! and [`excess_return`] against a benchmark such as buy-and-hold.
//!
//! Returns are fractions (`0.05` = +5%, `-0.18` = -18%), net of fees
//! and slippage already applied when the equity points were produced
//! (Step 4 default: 10 bps fees + 5 bps slippage per side). This
//! module only measures; it makes no profit or accuracy claim, and a
//! negative compounded OOS return is reported as measured. A start
//! equity must be finite and positive, an end equity finite and
//! non-negative (zero = wiped out, return exactly `-1.0`); anything
//! else yields `None` rather than a fabricated number.

/// One point on an equity curve: bar close (or fill) time in
/// milliseconds since the epoch, and account equity in quote currency.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EquityPoint {
    pub timestamp_ms: i64,
    pub equity: f64,
}

impl EquityPoint {
    /// Creates a point as recorded; validity is checked by the metric
    /// functions, not here.
    pub fn new(timestamp_ms: i64, equity: f64) -> Self {
        Self {
            timestamp_ms,
            equity,
        }
    }
}

/// A start equity is usable only when finite and strictly positive.
fn valid_start(equity: f64) -> bool {
    equity.is_finite() && equity > 0.0
}

/// An end equity is usable when finite and non-negative.
fn valid_end(equity: f64) -> bool {
    equity.is_finite() && equity >= 0.0
}

/// A return is usable when finite and at least `-1.0` (losing more
/// than everything is impossible long-only and unleveraged).
fn valid_return(value: f64) -> bool {
    value.is_finite() && value >= -1.0
}

/// Simple return from `start` to `end`: `end / start - 1`.
/// `None` when either value is invalid (see module validity rules).
pub fn simple_return(start: f64, end: f64) -> Option<f64> {
    if valid_start(start) && valid_end(end) {
        Some(end / start - 1.0)
    } else {
        None
    }
}

/// Total return of one equity curve: last point over first point.
/// Intermediate points do not affect the total (they feed drawdown /
/// volatility metrics elsewhere). One point yields `0.0`; an empty
/// curve or invalid first/last equity yields `None`.
pub fn total_return(equity: &[f64]) -> Option<f64> {
    match (equity.first(), equity.last()) {
        (Some(&start), Some(&end)) => simple_return(start, end),
        _ => None,
    }
}

/// Total return of a timestamped equity curve. Timestamps must be
/// strictly increasing; a duplicate or out-of-order timestamp means
/// the curve was assembled incorrectly and yields `None`.
pub fn total_return_points(points: &[EquityPoint]) -> Option<f64> {
    if points
        .windows(2)
        .any(|pair| pair[1].timestamp_ms <= pair[0].timestamp_ms)
    {
        return None;
    }
    match (points.first(), points.last()) {
        (Some(first), Some(last)) => simple_return(first.equity, last.equity),
        _ => None,
    }
}

/// Return of one fold's OOS equity curve (same math as
/// [`total_return`], named so call sites state the window measured).
/// The curve runs from equity carried into the test window to equity
/// after its last closed bar, fills at next-bar open: no look-ahead.
pub fn fold_return(equity: &[f64]) -> Option<f64> {
    total_return(equity)
}

/// OOS return of every fold, in fold order. Invalid folds stay `None`
/// in place so fold indices never shift.
pub fn per_fold_returns(folds: &[&[f64]]) -> Vec<Option<f64>> {
    folds.iter().map(|curve| fold_return(curve)).collect()
}

/// Chains period returns into one compounded return: `prod(1+r) - 1`.
/// This is how per-fold OOS returns combine into the headline total.
/// `None` for an empty slice or any invalid return; exactly `-1.0`
/// compounds to `-1.0` regardless of order.
pub fn compounded_return(returns: &[f64]) -> Option<f64> {
    if returns.is_empty() || returns.iter().any(|r| !valid_return(*r)) {
        return None;
    }
    Some(returns.iter().fold(1.0, |acc, r| acc * (1.0 + r)) - 1.0)
}

/// Compounded OOS return directly from per-fold equity curves.
/// `None` when there are no folds or any fold is invalid, so a
/// partial aggregate is never reported as the total.
pub fn compounded_fold_return(folds: &[&[f64]]) -> Option<f64> {
    let returns: Option<Vec<f64>> = folds.iter().map(|curve| fold_return(curve)).collect();
    compounded_return(&returns?)
}

/// Bar-to-bar simple returns along one equity curve (`len - 1`
/// values). `None` for fewer than two points or any invalid step.
pub fn bar_returns(equity: &[f64]) -> Option<Vec<f64>> {
    if equity.len() < 2 {
        return None;
    }
    equity
        .windows(2)
        .map(|pair| simple_return(pair[0], pair[1]))
        .collect()
}

/// Geometric excess over a benchmark: `(1+strategy)/(1+benchmark) - 1`.
/// The honest buy-and-hold comparison: strategy `-18%` vs buy-hold
/// `-24%` is about `+7.9%` excess while still losing money outright.
/// `None` for invalid inputs or a benchmark that lost everything.
pub fn excess_return(strategy: f64, benchmark: f64) -> Option<f64> {
    if valid_return(strategy) && valid_return(benchmark) && benchmark > -1.0 {
        Some((1.0 + strategy) / (1.0 + benchmark) - 1.0)
    } else {
        None
    }
}

/// Formats a return fraction as a signed percent, e.g. `+5.00%`.
/// Non-finite input formats as `n/a`, never `NaN%`.
pub fn format_percent(return_fraction: f64) -> String {
    if !return_fraction.is_finite() {
        return "n/a".to_string();
    }
    let normalized = if return_fraction == 0.0 {
        0.0
    } else {
        return_fraction
    };
    format!("{:+.2}%", normalized * 100.0)
}

/// Aggregate return picture across walk-forward folds: per-fold OOS
/// returns in fold order, their chained compounded total, mean and
/// median fold return, best/worst fold (earliest wins ties), and
/// counts of positive, negative, and exactly-flat folds.
#[derive(Debug, Clone, PartialEq)]
pub struct FoldReturnSummary {
    pub fold_count: usize,
    pub per_fold: Vec<f64>,
    pub compounded: f64,
    pub mean_fold_return: f64,
    pub median_fold_return: f64,
    pub best_fold_index: usize,
    pub best_fold_return: f64,
    pub worst_fold_index: usize,
    pub worst_fold_return: f64,
    pub positive_folds: usize,
    pub negative_folds: usize,
    pub flat_folds: usize,
}

/// Summarizes per-fold OOS equity curves. `None` when there are no
/// folds or any fold is invalid, so the summary always covers the
/// complete fold set it claims to.
pub fn summarize_folds(folds: &[&[f64]]) -> Option<FoldReturnSummary> {
    let per_fold: Vec<f64> = folds
        .iter()
        .map(|curve| fold_return(curve))
        .collect::<Option<_>>()?;
    let compounded = compounded_return(&per_fold)?;
    let fold_count = per_fold.len();
    let mean_fold_return = per_fold.iter().sum::<f64>() / fold_count as f64;
    let mut sorted = per_fold.clone();
    sorted.sort_by(f64::total_cmp);
    let median_fold_return = if fold_count % 2 == 1 {
        sorted[fold_count / 2]
    } else {
        (sorted[fold_count / 2 - 1] + sorted[fold_count / 2]) / 2.0
    };
    let (mut best, mut worst) = (0_usize, 0_usize);
    for (index, &value) in per_fold.iter().enumerate() {
        if value > per_fold[best] {
            best = index;
        }
        if value < per_fold[worst] {
            worst = index;
        }
    }
    Some(FoldReturnSummary {
        fold_count,
        best_fold_return: per_fold[best],
        worst_fold_return: per_fold[worst],
        positive_folds: per_fold.iter().filter(|r| **r > 0.0).count(),
        negative_folds: per_fold.iter().filter(|r| **r < 0.0).count(),
        flat_folds: per_fold.iter().filter(|r| **r == 0.0).count(),
        per_fold,
        compounded,
        mean_fold_return,
        median_fold_return,
        best_fold_index: best,
        worst_fold_index: worst,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(actual: f64, expected: f64) {
        assert!((actual - expected).abs() < 1e-12, "{actual} != {expected}");
    }

    #[test]
    fn total_return_uses_first_and_last_points() {
        close(total_return(&[100.0, 130.0, 90.0, 110.0]).unwrap(), 0.10);
        close(total_return(&[100.0]).unwrap(), 0.0);
        close(total_return(&[100.0, 0.0]).unwrap(), -1.0);
        assert_eq!(total_return(&[]), None);
        assert_eq!(total_return(&[0.0, 100.0]), None);
        assert_eq!(total_return(&[100.0, -1.0]), None);
        assert_eq!(total_return(&[100.0, f64::NAN]), None);
        assert_eq!(total_return(&[f64::INFINITY, 100.0]), None);
    }

    #[test]
    fn timestamped_curve_requires_increasing_time() {
        let good = [
            EquityPoint::new(1_000, 100.0),
            EquityPoint::new(2_000, 105.0),
            EquityPoint::new(3_000, 99.75),
        ];
        close(total_return_points(&good).unwrap(), -0.0025);
        let dup = [
            EquityPoint::new(1_000, 100.0),
            EquityPoint::new(1_000, 101.0),
        ];
        assert_eq!(total_return_points(&dup), None);
        let rev = [
            EquityPoint::new(2_000, 100.0),
            EquityPoint::new(1_000, 101.0),
        ];
        assert_eq!(total_return_points(&rev), None);
        assert_eq!(total_return_points(&[]), None);
    }

    #[test]
    fn per_fold_returns_keep_indices_and_mark_invalid() {
        let folds: [&[f64]; 3] = [&[100.0, 110.0], &[110.0, 99.0], &[]];
        let returns = per_fold_returns(&folds);
        assert_eq!(returns.len(), 3);
        close(returns[0].unwrap(), 0.10);
        close(returns[1].unwrap(), -0.10);
        assert_eq!(returns[2], None);
    }

    #[test]
    fn compounded_return_chains_folds() {
        close(compounded_return(&[0.10, -0.10]).unwrap(), -0.01);
        close(compounded_return(&[-0.18]).unwrap(), -0.18);
        close(compounded_return(&[0.50, -1.0, 0.50]).unwrap(), -1.0);
        assert_eq!(compounded_return(&[]), None);
        assert_eq!(compounded_return(&[-1.5]), None);
        assert_eq!(compounded_return(&[0.1, f64::NAN]), None);
    }

    #[test]
    fn compounded_fold_return_matches_manual_chain() {
        let folds: [&[f64]; 3] = [&[100.0, 120.0], &[120.0, 108.0], &[108.0, 108.0]];
        close(compounded_fold_return(&folds).unwrap(), 0.08); // 1.2*0.9*1.0-1
        assert_eq!(compounded_fold_return(&[]), None);
        let bad: [&[f64]; 2] = [&[100.0, 120.0], &[]];
        assert_eq!(compounded_fold_return(&bad), None);
    }

    #[test]
    fn bar_returns_step_by_step() {
        let bars = bar_returns(&[100.0, 110.0, 99.0]).unwrap();
        assert_eq!(bars.len(), 2);
        close(bars[0], 0.10);
        close(bars[1], -0.10);
        assert_eq!(bar_returns(&[100.0]), None);
        assert_eq!(bar_returns(&[100.0, 0.0, 50.0]), None);
    }

    #[test]
    fn excess_against_buy_and_hold() {
        // Step 4 shape: strategy ~-18%, buy-hold ~-24%, still a loss.
        let excess = excess_return(-0.18, -0.24).unwrap();
        close(excess, 0.82 / 0.76 - 1.0);
        assert!(excess > 0.0);
        assert_eq!(excess_return(-0.18, -1.0), None);
        assert_eq!(excess_return(f64::NAN, 0.0), None);
    }

    #[test]
    fn format_percent_signed_and_safe() {
        assert_eq!(format_percent(0.05), "+5.00%");
        assert_eq!(format_percent(-0.1834), "-18.34%");
        assert_eq!(format_percent(-0.0), "+0.00%");
        assert_eq!(format_percent(f64::NAN), "n/a");
    }

    #[test]
    fn summarize_folds_reports_full_picture() {
        let folds: [&[f64]; 4] = [
            &[100.0, 110.0],
            &[110.0, 99.0],
            &[99.0, 99.0],
            &[99.0, 118.8],
        ];
        let s = summarize_folds(&folds).unwrap();
        assert_eq!(s.fold_count, 4);
        close(s.per_fold[3], 0.20);
        close(s.compounded, 0.188); // 1.1*0.9*1.0*1.2-1
        close(s.mean_fold_return, 0.05);
        close(s.median_fold_return, 0.05);
        assert_eq!(s.best_fold_index, 3);
        assert_eq!(s.worst_fold_index, 1);
        close(s.worst_fold_return, -0.10);
        assert_eq!(
            (s.positive_folds, s.negative_folds, s.flat_folds),
            (2, 1, 1)
        );
        assert_eq!(summarize_folds(&[]), None);
        let bad: [&[f64]; 1] = [&[0.0, 100.0]];
        assert_eq!(summarize_folds(&bad), None);
    }

    #[test]
    fn single_losing_fold_stays_negative() {
        let folds: [&[f64]; 1] = [&[100.0, 82.0]];
        let s = summarize_folds(&folds).unwrap();
        close(s.compounded, -0.18);
        close(s.median_fold_return, -0.18);
        assert_eq!(s.negative_folds, 1);
        assert_eq!(s.best_fold_index, s.worst_fold_index);
    }
}
