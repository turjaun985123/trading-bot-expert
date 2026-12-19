//! Buy-and-hold benchmark over one bar range, or per walk-forward fold.
//!
//! Entry fills at the first bar's open in the range, exit at the last
//! bar's close, long-only, fee and slippage charged on both sides
//! (default 10 bps fee + 5 bps slippage per side). This is the passive
//! yardstick a strategy fold is compared against, not a strategy: no
//! profit or accuracy claim, a falling range reports a negative return,
//! and costs make even a flat range lose money. One continuous hold pays
//! entry/exit once; the per-fold benchmark pays both sides every fold,
//! matching a strategy flat between folds — do not conflate the two.
//! Equity points after entry are liquidation values (marked at each
//! close net of hypothetical exit costs); the last equals final equity.

use std::ops::Range;

/// One bar reduced to the prices this benchmark needs.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PriceBar {
    /// Bar open; entry fill reference for the first bar in a range.
    pub open: f64,
    /// Bar close; mark price, and exit reference on the last bar.
    pub close: f64,
}

impl PriceBar {
    /// Creates a bar from its open and close.
    pub fn new(open: f64, close: f64) -> Self {
        Self { open, close }
    }
}

/// Per-side transaction costs in basis points (1 bp = 0.01%).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BuyHoldCosts {
    /// Fee charged on notional, each side.
    pub fee_bps_per_side: f64,
    /// Adverse fill offset from the reference price, each side.
    pub slippage_bps_per_side: f64,
}

impl Default for BuyHoldCosts {
    /// Step 5 default: 10 bps fee + 5 bps slippage per side.
    fn default() -> Self {
        Self::new(10.0, 5.0)
    }
}

impl BuyHoldCosts {
    /// Creates costs from per-side fee and slippage in bps.
    pub fn new(fee_bps_per_side: f64, slippage_bps_per_side: f64) -> Self {
        Self {
            fee_bps_per_side,
            slippage_bps_per_side,
        }
    }

    /// Total per-side cost in bps (fee plus slippage).
    pub fn total_bps_per_side(&self) -> f64 {
        self.fee_bps_per_side + self.slippage_bps_per_side
    }

    /// Whether both components are finite, non-negative, below 100%.
    pub fn is_valid(&self) -> bool {
        [self.fee_bps_per_side, self.slippage_bps_per_side]
            .iter()
            .all(|bps| bps.is_finite() && *bps >= 0.0 && *bps < 10_000.0)
    }
}

/// Why a benchmark could not be computed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BuyHoldError {
    /// Initial equity was non-finite or not positive.
    InvalidInitialEquity,
    /// A cost component was non-finite, negative, or at least 100%.
    InvalidCosts,
    /// The range contained no bars.
    EmptyRange,
    /// The range extended past the available bars.
    RangeOutOfBounds {
        start: usize,
        end_exclusive: usize,
        bars: usize,
    },
    /// An open or close inside the range was NaN or infinite.
    NonFinitePrice { index: usize },
    /// An open or close inside the range was zero or negative.
    NonPositivePrice { index: usize },
    /// No fold ranges were supplied.
    EmptyFolds,
    /// One fold range failed; `fold_index` identifies it.
    InvalidFold {
        fold_index: usize,
        source: Box<BuyHoldError>,
    },
    /// Arithmetic overflowed to a non-finite equity.
    Overflow,
}

/// Measured buy-and-hold outcome over one range.
#[derive(Debug, Clone, PartialEq)]
pub struct BuyHoldResult {
    /// First bar index in the range.
    pub start: usize,
    /// End bar index (exclusive).
    pub end_exclusive: usize,
    /// Equity before entry.
    pub initial_equity: f64,
    /// Equity after exit costs on the last bar.
    pub final_equity: f64,
    /// First bar's open (entry reference, before slippage).
    pub entry_open: f64,
    /// Last bar's close (exit reference, before slippage).
    pub exit_close: f64,
    /// Actual entry fill: open marked up by slippage.
    pub entry_fill: f64,
    /// Actual exit fill: close marked down by slippage.
    pub exit_fill: f64,
    /// Price return ignoring costs: `exit_close / entry_open - 1`.
    pub gross_return: f64,
    /// Return after fee and slippage on both sides.
    pub net_return: f64,
    /// `gross_return - net_return`, in return fraction points.
    pub cost_drag: f64,
    /// Largest peak-to-trough fall of the liquidation equity curve.
    pub max_drawdown_fraction: f64,
    /// Initial equity, then one liquidation value per bar in range.
    pub equity_curve: Vec<f64>,
}

impl BuyHoldResult {
    /// Number of bars held.
    pub fn bars_held(&self) -> usize {
        self.end_exclusive - self.start
    }

    /// Whether net return is strictly positive after costs (measured sign only).
    pub fn net_positive(&self) -> bool {
        self.net_return > 0.0
    }
}

/// Per-fold buy-and-hold benchmark, equity carried fold to fold.
#[derive(Debug, Clone, PartialEq)]
pub struct BuyHoldFolds {
    /// Equity before the first fold.
    pub initial_equity: f64,
    /// One result per supplied range, in supplied order.
    pub folds: Vec<BuyHoldResult>,
}

impl BuyHoldFolds {
    /// Equity after the last fold.
    pub fn final_equity(&self) -> f64 {
        self.folds
            .last()
            .map_or(self.initial_equity, |f| f.final_equity)
    }

    /// Compounded net return across folds, costs paid every fold.
    pub fn compounded_net_return(&self) -> f64 {
        self.final_equity() / self.initial_equity - 1.0
    }

    /// Net return of each fold, in order.
    pub fn fold_net_returns(&self) -> Vec<f64> {
        self.folds.iter().map(|fold| fold.net_return).collect()
    }

    /// Number of folds whose net return was strictly positive.
    pub fn positive_folds(&self) -> usize {
        self.folds.iter().filter(|fold| fold.net_positive()).count()
    }
}

fn validate_range(bars: &[PriceBar], range: &Range<usize>) -> Result<(), BuyHoldError> {
    if range.start >= range.end {
        return Err(BuyHoldError::EmptyRange);
    }
    if range.end > bars.len() {
        return Err(BuyHoldError::RangeOutOfBounds {
            start: range.start,
            end_exclusive: range.end,
            bars: bars.len(),
        });
    }
    for (offset, bar) in bars[range.clone()].iter().enumerate() {
        let index = range.start + offset;
        if !bar.open.is_finite() || !bar.close.is_finite() {
            return Err(BuyHoldError::NonFinitePrice { index });
        }
        if bar.open <= 0.0 || bar.close <= 0.0 {
            return Err(BuyHoldError::NonPositivePrice { index });
        }
    }
    Ok(())
}

/// Buy-and-hold over `range`: enter at first open, exit at last close,
/// fee and slippage on both sides (a single-bar range pays both). Net
/// return: `(exit/entry) * (1-slip)/(1+slip) * (1-fee)^2 - 1`.
pub fn buy_and_hold(
    bars: &[PriceBar],
    range: Range<usize>,
    initial_equity: f64,
    costs: BuyHoldCosts,
) -> Result<BuyHoldResult, BuyHoldError> {
    if !initial_equity.is_finite() || initial_equity <= 0.0 {
        return Err(BuyHoldError::InvalidInitialEquity);
    }
    if !costs.is_valid() {
        return Err(BuyHoldError::InvalidCosts);
    }
    validate_range(bars, &range)?;
    let held = &bars[range.clone()];
    let (entry_open, exit_close) = (held[0].open, held[held.len() - 1].close);
    let fee = costs.fee_bps_per_side / 10_000.0;
    let slip = costs.slippage_bps_per_side / 10_000.0;
    // Units bought after the entry fee; each mark then applies exit
    // slippage and fee, giving liquidation equity per bar.
    let units = initial_equity * (1.0 - fee) / (entry_open * (1.0 + slip));
    if !units.is_finite() {
        return Err(BuyHoldError::Overflow);
    }
    let mut equity_curve = Vec::with_capacity(held.len() + 1);
    equity_curve.push(initial_equity);
    let (mut peak, mut max_drawdown) = (initial_equity, 0.0_f64);
    for bar in held {
        let equity = units * bar.close * (1.0 - slip) * (1.0 - fee);
        if !equity.is_finite() {
            return Err(BuyHoldError::Overflow);
        }
        peak = peak.max(equity);
        max_drawdown = max_drawdown.max((peak - equity) / peak);
        equity_curve.push(equity);
    }
    let final_equity = *equity_curve.last().unwrap_or(&initial_equity);
    let gross_return = exit_close / entry_open - 1.0;
    let net_return = final_equity / initial_equity - 1.0;
    Ok(BuyHoldResult {
        start: range.start,
        end_exclusive: range.end,
        initial_equity,
        final_equity,
        entry_open,
        exit_close,
        entry_fill: entry_open * (1.0 + slip),
        exit_fill: exit_close * (1.0 - slip),
        gross_return,
        net_return,
        cost_drag: gross_return - net_return,
        max_drawdown_fraction: max_drawdown,
        equity_curve,
    })
}

/// Buy-and-hold for each fold range in order, equity carried forward,
/// entry/exit costs paid again every fold. Ranges are taken as supplied
/// (chronological test windows); overlap is the caller's responsibility.
pub fn buy_and_hold_folds(
    bars: &[PriceBar],
    ranges: &[Range<usize>],
    initial_equity: f64,
    costs: BuyHoldCosts,
) -> Result<BuyHoldFolds, BuyHoldError> {
    if ranges.is_empty() {
        return Err(BuyHoldError::EmptyFolds);
    }
    let mut equity = initial_equity;
    let mut folds = Vec::with_capacity(ranges.len());
    for (fold_index, range) in ranges.iter().enumerate() {
        let result = buy_and_hold(bars, range.clone(), equity, costs).map_err(|source| {
            BuyHoldError::InvalidFold {
                fold_index,
                source: Box::new(source),
            }
        })?;
        equity = result.final_equity;
        folds.push(result);
    }
    Ok(BuyHoldFolds {
        initial_equity,
        folds,
    })
}

/// Net return at several slippage levels (bps/side), fee fixed:
/// `(slippage_bps, net_return)` in input order — cost sensitivity.
pub fn slippage_sensitivity(
    bars: &[PriceBar],
    range: Range<usize>,
    fee_bps_per_side: f64,
    slippage_bps_levels: &[f64],
) -> Result<Vec<(f64, f64)>, BuyHoldError> {
    let mut out = Vec::with_capacity(slippage_bps_levels.len());
    for level in slippage_bps_levels {
        let costs = BuyHoldCosts::new(fee_bps_per_side, *level);
        out.push((
            *level,
            buy_and_hold(bars, range.clone(), 1.0, costs)?.net_return,
        ));
    }
    Ok(out)
}

/// Geometric excess over this benchmark, `(1+strategy)/(1+benchmark)-1`;
/// `None` if either is non-finite or at/below -100%. Positive only means
/// losing less or gaining more than holding — not proof of profitability.
pub fn excess_return(strategy_net: f64, benchmark_net: f64) -> Option<f64> {
    let valid = |r: f64| r.is_finite() && r > -1.0;
    if valid(strategy_net) && valid(benchmark_net) {
        Some((1.0 + strategy_net) / (1.0 + benchmark_net) - 1.0)
    } else {
        None
    }
}

/// One-line measured summary; wording never claims profitability.
pub fn summary_line(result: &BuyHoldResult) -> String {
    format!(
        "buy_hold bars={} entry={:.2} exit={:.2} gross={:.2}% \
         net={:.2}% cost_drag={:.2}% max_drawdown={:.2}%",
        result.bars_held(),
        result.entry_open,
        result.exit_close,
        result.gross_return * 100.0,
        result.net_return * 100.0,
        result.cost_drag * 100.0,
        result.max_drawdown_fraction * 100.0,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(actual: f64, expected: f64) -> bool {
        (actual - expected).abs() < 1e-9
    }

    fn bars(pairs: &[(f64, f64)]) -> Vec<PriceBar> {
        pairs.iter().map(|(o, c)| PriceBar::new(*o, *c)).collect()
    }

    #[test]
    fn net_return_charges_fee_and_slippage_both_sides() {
        let data = bars(&[(100.0, 105.0), (105.0, 110.0)]);
        let r = buy_and_hold(&data, 0..2, 1_000.0, BuyHoldCosts::default()).expect("valid");
        // fee 0.001, slip 0.0005 per side, applied as documented.
        let expected = 1.10 * 0.9995 / 1.0005 * (1.0 - 0.001_f64).powi(2) - 1.0;
        assert!(close(r.gross_return, 0.10) && close(r.net_return, expected));
        assert!(close(r.final_equity, 1_000.0 * (1.0 + expected)));
        assert!(close(r.entry_fill, 100.05) && close(r.exit_fill, 110.0 * 0.9995));
        assert!(close(r.cost_drag, r.gross_return - r.net_return));
        assert_eq!(r.bars_held(), 2);
        assert!(r.net_positive());
        assert!(close(BuyHoldCosts::default().total_bps_per_side(), 15.0));
        assert!(summary_line(&r).contains("buy_hold bars=2"));
    }

    #[test]
    fn zero_costs_net_equals_gross_and_flat_is_zero() {
        let free = BuyHoldCosts::new(0.0, 0.0);
        let data = bars(&[(50.0, 40.0), (40.0, 25.0)]);
        let r = buy_and_hold(&data, 0..2, 200.0, free).expect("valid");
        assert!(close(r.net_return, -0.50) && close(r.cost_drag, 0.0));
        assert!(!r.net_positive());
        let flat = bars(&[(80.0, 80.0), (80.0, 80.0)]);
        let r = buy_and_hold(&flat, 0..2, 200.0, free).expect("valid");
        assert!(close(r.net_return, 0.0) && close(r.final_equity, 200.0));
    }

    #[test]
    fn costs_make_flat_lose_and_holding_longer_adds_no_cost() {
        let flat = bars(&[(80.0, 80.0); 3]);
        let costs = BuyHoldCosts::default();
        let long = buy_and_hold(&flat, 0..3, 1.0, costs).expect("valid");
        let one = buy_and_hold(&flat, 1..2, 1.0, costs).expect("valid");
        // Only entry and exit charge, however many bars are held.
        assert!(long.net_return < 0.0 && close(long.net_return, one.net_return));
        assert!(close(long.gross_return, 0.0));
        assert!(close(long.cost_drag, -long.net_return));
        assert_eq!(one.bars_held(), 1);
    }

    #[test]
    fn equity_curve_is_liquidation_value_with_drawdown() {
        let free = BuyHoldCosts::new(0.0, 0.0);
        let data = bars(&[(100.0, 120.0), (120.0, 90.0), (90.0, 108.0)]);
        let r = buy_and_hold(&data, 0..3, 1_000.0, free).expect("valid");
        assert_eq!(r.equity_curve.len(), 4);
        assert!(close(r.equity_curve[1], 1_200.0) && close(r.equity_curve[2], 900.0));
        assert!(close(r.equity_curve[3], r.final_equity));
        assert!(close(r.max_drawdown_fraction, 0.25) && close(r.net_return, 0.08));
        let free = BuyHoldCosts::new(0.0, 0.0);
        let data = bars(&[(10.0, 20.0), (200.0, 100.0), (100.0, 150.0), (150.0, 1.0)]);
        let r = buy_and_hold(&data, 1..3, 500.0, free).expect("valid");
        assert!(close(r.entry_open, 200.0) && close(r.exit_close, 150.0));
        assert!(close(r.net_return, -0.25));
        assert_eq!((r.start, r.end_exclusive), (1, 3));
    }

    #[test]
    fn per_fold_benchmark_pays_costs_every_fold() {
        let flat = bars(&[(100.0, 100.0); 4]);
        let costs = BuyHoldCosts::default();
        let folds = buy_and_hold_folds(&flat, &[0..2, 2..4], 1_000.0, costs).expect("valid");
        let continuous = buy_and_hold(&flat, 0..4, 1_000.0, costs).expect("valid");
        let per_fold = folds.fold_net_returns();
        assert_eq!(per_fold.len(), 2);
        assert!(close(per_fold[0], per_fold[1]));
        assert!(close(per_fold[0], continuous.net_return));
        // Two entries/exits compound to a larger loss than one hold.
        assert!(folds.compounded_net_return() < continuous.net_return);
        assert!(close(
            folds.compounded_net_return(),
            (1.0 + per_fold[0]).powi(2) - 1.0
        ));
        assert_eq!(folds.positive_folds(), 0);
        assert!(close(
            folds.folds[1].initial_equity,
            folds.folds[0].final_equity
        ));
    }

    #[test]
    fn sensitivity_is_monotonic_and_excess_is_geometric() {
        let data = bars(&[(100.0, 90.0), (90.0, 99.0)]);
        let levels = [0.0, 5.0, 10.0, 15.0, 20.0];
        let rows = slippage_sensitivity(&data, 0..2, 10.0, &levels).expect("valid");
        assert_eq!(rows.len(), 5);
        for pair in rows.windows(2) {
            assert!(pair[1].1 < pair[0].1);
        }
        assert!(close(rows[0].0, 0.0) && close(rows[4].0, 20.0));
        // Both negative: excess can be positive while both lose money.
        let excess = excess_return(-0.05, -0.10).expect("valid returns");
        assert!(close(excess, 0.95 / 0.90 - 1.0));
        assert!(excess_return(-1.0, 0.0).is_none());
        assert!(excess_return(0.0, f64::NAN).is_none());
    }

    #[test]
    fn invalid_inputs_are_rejected() {
        let data = bars(&[(100.0, 100.0), (100.0, f64::NAN), (0.0, 100.0)]);
        let costs = BuyHoldCosts::default();
        let bad = buy_and_hold(&data, 0..1, 0.0, costs);
        assert_eq!(bad, Err(BuyHoldError::InvalidInitialEquity));
        let bad = buy_and_hold(&data, 0..1, 100.0, BuyHoldCosts::new(-1.0, 5.0));
        assert_eq!(bad, Err(BuyHoldError::InvalidCosts));
        assert_eq!(
            buy_and_hold(&data, 1..1, 100.0, costs),
            Err(BuyHoldError::EmptyRange)
        );
        let oob = BuyHoldError::RangeOutOfBounds {
            start: 0,
            end_exclusive: 9,
            bars: 3,
        };
        assert_eq!(buy_and_hold(&data, 0..9, 100.0, costs), Err(oob.clone()));
        let bad = buy_and_hold(&data, 0..2, 100.0, costs);
        assert_eq!(bad, Err(BuyHoldError::NonFinitePrice { index: 1 }));
        let bad = buy_and_hold(&data, 2..3, 100.0, costs);
        assert_eq!(bad, Err(BuyHoldError::NonPositivePrice { index: 2 }));
        assert_eq!(
            buy_and_hold_folds(&data, &[], 100.0, costs),
            Err(BuyHoldError::EmptyFolds)
        );
        let bad = buy_and_hold_folds(&data, &[0..1, 0..9], 100.0, costs);
        let err = BuyHoldError::InvalidFold {
            fold_index: 1,
            source: Box::new(oob),
        };
        assert_eq!(bad, Err(err));
    }
}
