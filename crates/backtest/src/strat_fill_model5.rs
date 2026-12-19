//! Next-open fill model with adverse per-side costs and force-close.
//!
//! Signals are produced on a *closed* bar and can only fill at the open of
//! the following bar, which prevents look-ahead bias from trading on a bar
//! whose close was not yet known. Fees and slippage, expressed in basis
//! points (bps), are always applied adversely: a buy fills above the raw
//! open and a sell fills below it. A position still open at the end of the
//! evaluated range is force-closed at the final bar's close, again with
//! adverse costs, so no open position is silently carried past the range.
//!
//! This module only models fills for backtesting. It places no orders and
//! makes no claim about profitability.

/// Basis points in one whole unit (100%).
pub const BPS_PER_UNIT: f64 = 10_000.0;

/// Default fee charged per side, in basis points.
pub const DEFAULT_FEE_BPS: f64 = 10.0;

/// Default slippage assumed per side, in basis points.
pub const DEFAULT_SLIPPAGE_BPS: f64 = 5.0;

/// Direction of a fill.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FillSide {
    /// Buying to open (or add to) a long position.
    Buy,
    /// Selling to close (or reduce) a long position.
    Sell,
}

/// Per-side trading costs in basis points.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CostBps {
    /// Fee charged per side, in basis points.
    pub fee_bps: f64,
    /// Slippage assumed per side, in basis points.
    pub slippage_bps: f64,
}

impl CostBps {
    /// Creates a cost schedule, rejecting negative or non-finite values.
    pub fn new(fee_bps: f64, slippage_bps: f64) -> Result<Self, FillError> {
        if !fee_bps.is_finite() || fee_bps < 0.0 {
            return Err(FillError::InvalidCostBps);
        }
        if !slippage_bps.is_finite() || slippage_bps < 0.0 {
            return Err(FillError::InvalidCostBps);
        }
        Ok(Self {
            fee_bps,
            slippage_bps,
        })
    }

    /// The default schedule: 10 bps fee plus 5 bps slippage per side.
    pub fn default_schedule() -> Self {
        Self {
            fee_bps: DEFAULT_FEE_BPS,
            slippage_bps: DEFAULT_SLIPPAGE_BPS,
        }
    }

    /// A zero-cost schedule, useful only as a sensitivity baseline.
    pub fn zero() -> Self {
        Self {
            fee_bps: 0.0,
            slippage_bps: 0.0,
        }
    }

    /// Total adverse cost per side, in basis points.
    pub fn total_bps(&self) -> f64 {
        self.fee_bps + self.slippage_bps
    }

    /// Total adverse cost per side as a fraction (for example 0.0015).
    pub fn total_fraction(&self) -> f64 {
        self.total_bps() / BPS_PER_UNIT
    }
}

impl Default for CostBps {
    fn default() -> Self {
        Self::default_schedule()
    }
}

/// A single modelled fill.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Fill {
    /// Index of the bar on which the fill occurs.
    pub bar_index: usize,
    /// Direction of the fill.
    pub side: FillSide,
    /// Market price before costs (next open, or final close if forced).
    pub raw_price: f64,
    /// Price after adverse costs; this is what PnL must use.
    pub fill_price: f64,
    /// Total adverse cost applied, in basis points.
    pub cost_bps: f64,
    /// True when this fill is a force-close at the end of the range.
    pub forced: bool,
}

/// Why a fill could not be modelled.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FillError {
    /// Fee or slippage was negative or non-finite.
    InvalidCostBps,
    /// A price was non-positive or non-finite.
    InvalidPrice,
    /// The signal bar has no following bar to fill on.
    NoNextBar,
    /// The price series was empty.
    EmptySeries,
}

impl std::fmt::Display for FillError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let message = match self {
            FillError::InvalidCostBps => "cost bps must be finite and non-negative",
            FillError::InvalidPrice => "price must be finite and positive",
            FillError::NoNextBar => "signal bar has no next bar to fill on",
            FillError::EmptySeries => "price series is empty",
        };
        f.write_str(message)
    }
}

impl std::error::Error for FillError {}

/// Applies next-open fills and end-of-range force-closes under one cost
/// schedule.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FillModel {
    costs: CostBps,
}

impl FillModel {
    /// Creates a fill model from a validated cost schedule.
    pub fn new(costs: CostBps) -> Self {
        Self { costs }
    }

    /// Creates a fill model with the default 10 bps fee + 5 bps slippage.
    pub fn with_default_costs() -> Self {
        Self::new(CostBps::default_schedule())
    }

    /// The cost schedule this model applies.
    pub fn costs(&self) -> CostBps {
        self.costs
    }

    /// Adverse fill price for `side` at raw market price `raw_price`.
    ///
    /// Buys are marked up and sells are marked down by the total per-side
    /// cost, so costs can never flatter the result.
    pub fn adverse_price(&self, side: FillSide, raw_price: f64) -> Result<f64, FillError> {
        check_price(raw_price)?;
        let fraction = self.costs.total_fraction();
        let price = match side {
            FillSide::Buy => raw_price * (1.0 + fraction),
            FillSide::Sell => raw_price * (1.0 - fraction),
        };
        check_price(price)?;
        Ok(price)
    }

    /// Fills a signal generated on closed bar `signal_bar` at the open of
    /// bar `signal_bar + 1`.
    ///
    /// `opens` holds the open price of every bar in the range. Returns
    /// [`FillError::NoNextBar`] when the signal falls on the final bar:
    /// there is no next open inside the range, so the trade must not
    /// happen rather than filling at a price outside the evaluation.
    pub fn next_open_fill(
        &self,
        side: FillSide,
        signal_bar: usize,
        opens: &[f64],
    ) -> Result<Fill, FillError> {
        if opens.is_empty() {
            return Err(FillError::EmptySeries);
        }
        let fill_bar = signal_bar.checked_add(1).ok_or(FillError::NoNextBar)?;
        let raw_price = *opens.get(fill_bar).ok_or(FillError::NoNextBar)?;
        self.make_fill(side, fill_bar, raw_price, false)
    }

    /// Force-closes a long position at the final bar's close.
    ///
    /// `closes` holds the close price of every bar in the range. The exit
    /// is a sell with adverse costs and is flagged `forced`, so reports
    /// can distinguish it from a strategy-driven exit. This guarantees an
    /// open position is realised inside the range instead of being valued
    /// at an unrealised mark.
    pub fn force_close(&self, closes: &[f64]) -> Result<Fill, FillError> {
        let last = closes.len().checked_sub(1).ok_or(FillError::EmptySeries)?;
        self.make_fill(FillSide::Sell, last, closes[last], true)
    }

    /// Resolves an exit for a position opened earlier in the range.
    ///
    /// If `exit_signal_bar` is `Some`, the exit fills at the next open
    /// after that signal; if that signal is on the final bar (no next
    /// open exists) or `exit_signal_bar` is `None`, the position is
    /// force-closed at the final close instead.
    pub fn resolve_exit(
        &self,
        exit_signal_bar: Option<usize>,
        opens: &[f64],
        closes: &[f64],
    ) -> Result<Fill, FillError> {
        if let Some(signal_bar) = exit_signal_bar {
            match self.next_open_fill(FillSide::Sell, signal_bar, opens) {
                Ok(fill) => return Ok(fill),
                Err(FillError::NoNextBar) => {}
                Err(other) => return Err(other),
            }
        }
        self.force_close(closes)
    }

    /// Net return of a long round trip, as a fraction.
    ///
    /// Uses the cost-adjusted fill prices of both legs, so the result is
    /// net of fees and slippage on entry and exit. A negative value is a
    /// loss; this function reports it as-is.
    pub fn round_trip_return(entry: &Fill, exit: &Fill) -> Result<f64, FillError> {
        check_price(entry.fill_price)?;
        check_price(exit.fill_price)?;
        Ok(exit.fill_price / entry.fill_price - 1.0)
    }

    fn make_fill(
        &self,
        side: FillSide,
        bar_index: usize,
        raw_price: f64,
        forced: bool,
    ) -> Result<Fill, FillError> {
        Ok(Fill {
            bar_index,
            side,
            raw_price,
            fill_price: self.adverse_price(side, raw_price)?,
            cost_bps: self.costs.total_bps(),
            forced,
        })
    }
}

impl Default for FillModel {
    fn default() -> Self {
        Self::with_default_costs()
    }
}

/// Validates that a price can be traded at: finite and strictly positive.
fn check_price(price: f64) -> Result<(), FillError> {
    if price.is_finite() && price > 0.0 {
        Ok(())
    } else {
        Err(FillError::InvalidPrice)
    }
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
    fn buy_fills_above_raw_and_sell_below() {
        let model = FillModel::with_default_costs();
        // 15 bps total: buy 100 -> 100.15, sell 100 -> 99.85.
        approx(model.adverse_price(FillSide::Buy, 100.0).unwrap(), 100.15);
        approx(model.adverse_price(FillSide::Sell, 100.0).unwrap(), 99.85);
    }

    #[test]
    fn signal_fills_at_next_open_not_signal_bar() {
        let model = FillModel::with_default_costs();
        let opens = [10.0, 20.0, 30.0];
        let fill = model.next_open_fill(FillSide::Buy, 0, &opens).unwrap();
        assert_eq!(fill.bar_index, 1);
        approx(fill.raw_price, 20.0);
        approx(fill.fill_price, 20.03);
        assert!(!fill.forced);
        approx(fill.cost_bps, 15.0);
    }

    #[test]
    fn signal_on_last_bar_has_no_next_open() {
        let model = FillModel::with_default_costs();
        let opens = [10.0, 20.0];
        assert_eq!(
            model.next_open_fill(FillSide::Buy, 1, &opens),
            Err(FillError::NoNextBar)
        );
        assert_eq!(
            model.next_open_fill(FillSide::Buy, 0, &[]),
            Err(FillError::EmptySeries)
        );
    }

    #[test]
    fn force_close_sells_at_final_close_with_costs() {
        let model = FillModel::with_default_costs();
        let closes = [50.0, 60.0, 80.0];
        let fill = model.force_close(&closes).unwrap();
        assert_eq!(fill.bar_index, 2);
        assert_eq!(fill.side, FillSide::Sell);
        assert!(fill.forced);
        approx(fill.raw_price, 80.0);
        approx(fill.fill_price, 79.88);
        assert_eq!(model.force_close(&[]), Err(FillError::EmptySeries));
    }

    #[test]
    fn resolve_exit_falls_back_to_force_close() {
        let model = FillModel::with_default_costs();
        let opens = [10.0, 20.0, 30.0];
        let closes = [11.0, 21.0, 31.0];
        // Exit signal with a next bar fills at that next open.
        let normal = model.resolve_exit(Some(0), &opens, &closes).unwrap();
        assert_eq!(normal.bar_index, 1);
        assert!(!normal.forced);
        // Exit signal on the last bar, and no signal at all, force-close.
        let late = model.resolve_exit(Some(2), &opens, &closes).unwrap();
        assert!(late.forced);
        assert_eq!(late.bar_index, 2);
        let none = model.resolve_exit(None, &opens, &closes).unwrap();
        assert!(none.forced);
        approx(none.raw_price, 31.0);
    }

    #[test]
    fn round_trip_return_is_net_of_both_sides() {
        let model = FillModel::with_default_costs();
        let opens = [100.0, 100.0, 100.0];
        let entry = model.next_open_fill(FillSide::Buy, 0, &opens).unwrap();
        let exit = model.next_open_fill(FillSide::Sell, 1, &opens).unwrap();
        // Flat market: the only movement is 15 bps paid on each side.
        let net = FillModel::round_trip_return(&entry, &exit).unwrap();
        approx(net, 99.85 / 100.15 - 1.0);
        assert!(net < 0.0);
    }

    #[test]
    fn zero_costs_fill_at_raw_price() {
        let model = FillModel::new(CostBps::zero());
        approx(model.adverse_price(FillSide::Buy, 42.0).unwrap(), 42.0);
        approx(model.adverse_price(FillSide::Sell, 42.0).unwrap(), 42.0);
    }

    #[test]
    fn invalid_costs_and_prices_are_rejected() {
        assert_eq!(CostBps::new(-1.0, 5.0), Err(FillError::InvalidCostBps));
        assert_eq!(CostBps::new(10.0, f64::NAN), Err(FillError::InvalidCostBps));
        let model = FillModel::with_default_costs();
        assert_eq!(
            model.adverse_price(FillSide::Buy, 0.0),
            Err(FillError::InvalidPrice)
        );
        assert_eq!(
            model.next_open_fill(FillSide::Buy, 0, &[10.0, -5.0]),
            Err(FillError::InvalidPrice)
        );
    }
}
