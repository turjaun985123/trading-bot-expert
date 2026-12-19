//! Mark-to-market equity while a position is open.
//!
//! A closed-trade curve only moves at exit, hiding intra-position
//! drawdown. Walk-forward needs the honest version: at every bar, equity
//! is cash plus the open long position at that bar's mark price, plus a
//! liquidation value deducting the hypothetical exit cost (fees plus
//! slippage, bps per side) so exiting is never valued as free. Marking
//! uses only the caller-supplied price (no look-ahead); callers mark on
//! closed bars and fill at the next open. Market-agnostic, no
//! credentials, no orders, no performance claims; invalid input is
//! reported through [`EquityMarkError`] instead of panicking.

use std::fmt;

/// Errors returned when marking a position to market.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EquityMarkError {
    /// Cash was negative or not finite.
    InvalidCash,
    /// Quantity was negative or not finite (long-only: no shorts).
    InvalidQuantity,
    /// Entry price was not positive and finite while quantity was held.
    InvalidEntryPrice,
    /// Mark price was not positive and finite.
    InvalidMarkPrice,
    /// Exit cost was outside `0..10_000` basis points or not finite.
    InvalidExitCostBps,
    /// Mark timestamps were not strictly increasing.
    MarksOutOfOrder,
}

impl fmt::Display for EquityMarkError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let message = match self {
            Self::InvalidCash => "cash must be finite and >= 0",
            Self::InvalidQuantity => "quantity must be finite and >= 0 (long-only)",
            Self::InvalidEntryPrice => "entry price must be finite and > 0",
            Self::InvalidMarkPrice => "mark price must be finite and > 0",
            Self::InvalidExitCostBps => "exit cost must be finite and in 0..10000 bps",
            Self::MarksOutOfOrder => "mark timestamps must be strictly increasing",
        };
        f.write_str(message)
    }
}

impl std::error::Error for EquityMarkError {}

/// A single long-only position plus the cash held alongside it.
///
/// `cash` remains after the entry fill; zero `quantity` means flat.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MarkedPosition {
    /// Free cash in account currency units. Must be finite and >= 0.
    pub cash: f64,
    /// Asset quantity held. Must be finite and >= 0 (long-only).
    pub quantity: f64,
    /// Average entry fill price per unit. Must be > 0 while holding.
    pub entry_price: f64,
}

impl MarkedPosition {
    /// Creates a position, validating cash, quantity, and entry price.
    pub fn new(cash: f64, quantity: f64, entry_price: f64) -> Result<Self, EquityMarkError> {
        if !cash.is_finite() || cash < 0.0 {
            return Err(EquityMarkError::InvalidCash);
        }
        if !quantity.is_finite() || quantity < 0.0 {
            return Err(EquityMarkError::InvalidQuantity);
        }
        if quantity > 0.0 && (!entry_price.is_finite() || entry_price <= 0.0) {
            return Err(EquityMarkError::InvalidEntryPrice);
        }
        Ok(Self {
            cash,
            quantity,
            entry_price,
        })
    }

    /// A flat position holding only cash.
    pub fn flat(cash: f64) -> Result<Self, EquityMarkError> {
        Self::new(cash, 0.0, 0.0)
    }

    /// True when no asset is held.
    pub fn is_flat(&self) -> bool {
        self.quantity == 0.0
    }

    /// Mark-to-market equity: `cash + quantity * mark`, gross of exit cost.
    pub fn equity(&self, mark_price: f64) -> Result<f64, EquityMarkError> {
        check_mark_price(mark_price)?;
        Ok(self.cash + self.quantity * mark_price)
    }

    /// Equity if exited at `mark_price`, deducting `exit_cost_bps` (fees
    /// plus slippage) from proceeds; 15 bps values proceeds 0.15% lower.
    pub fn liquidation_value(
        &self,
        mark_price: f64,
        exit_cost_bps: f64,
    ) -> Result<f64, EquityMarkError> {
        check_mark_price(mark_price)?;
        check_exit_cost_bps(exit_cost_bps)?;
        let proceeds = self.quantity * mark_price * (1.0 - exit_cost_bps / 10_000.0);
        Ok(self.cash + proceeds)
    }

    /// Unrealized PnL: `quantity * (mark - entry)`; zero when flat.
    pub fn unrealized_pnl(&self, mark_price: f64) -> Result<f64, EquityMarkError> {
        check_mark_price(mark_price)?;
        if self.is_flat() {
            return Ok(0.0);
        }
        Ok(self.quantity * (mark_price - self.entry_price))
    }

    /// Unrealized return versus entry as a fraction; zero when flat.
    pub fn unrealized_return(&self, mark_price: f64) -> Result<f64, EquityMarkError> {
        check_mark_price(mark_price)?;
        if self.is_flat() {
            return Ok(0.0);
        }
        Ok(mark_price / self.entry_price - 1.0)
    }

    /// Fraction of marked equity exposed: `quantity * mark / equity`.
    pub fn exposure_fraction(&self, mark_price: f64) -> Result<f64, EquityMarkError> {
        let equity = self.equity(mark_price)?;
        if equity <= 0.0 {
            return Ok(0.0);
        }
        Ok(self.quantity * mark_price / equity)
    }
}

/// One bar's mark-to-market snapshot of a position.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MarkPoint {
    /// Bar timestamp in milliseconds since the Unix epoch.
    pub timestamp_ms: i64,
    /// Price the position was marked at for this bar.
    pub mark_price: f64,
    /// Gross mark-to-market equity: cash plus position value.
    pub equity: f64,
    /// Equity net of the hypothetical exit cost at this mark.
    pub liquidation_value: f64,
    /// Unrealized profit or loss versus entry at this mark.
    pub unrealized_pnl: f64,
}

/// Marks `position` at each `(timestamp_ms, mark_price)` in `marks`.
/// Timestamps must be strictly increasing; the position is held constant,
/// so callers re-mark after a fill. Empty `marks` yields an empty series.
pub fn mark_series(
    position: &MarkedPosition,
    marks: &[(i64, f64)],
    exit_cost_bps: f64,
) -> Result<Vec<MarkPoint>, EquityMarkError> {
    check_exit_cost_bps(exit_cost_bps)?;
    let mut points = Vec::with_capacity(marks.len());
    let mut previous_timestamp: Option<i64> = None;
    for &(timestamp_ms, mark_price) in marks {
        if let Some(previous) = previous_timestamp {
            if timestamp_ms <= previous {
                return Err(EquityMarkError::MarksOutOfOrder);
            }
        }
        previous_timestamp = Some(timestamp_ms);
        points.push(MarkPoint {
            timestamp_ms,
            mark_price,
            equity: position.equity(mark_price)?,
            liquidation_value: position.liquidation_value(mark_price, exit_cost_bps)?,
            unrealized_pnl: position.unrealized_pnl(mark_price)?,
        });
    }
    Ok(points)
}

/// Summary of a marked equity series, including intra-position drawdown.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MarkSummary {
    /// Number of marked bars.
    pub points: usize,
    /// Gross equity at the first mark (0.0 for an empty series).
    pub start_equity: f64,
    /// Gross equity at the last mark (0.0 for an empty series).
    pub end_equity: f64,
    /// Highest gross equity seen at any mark.
    pub peak_equity: f64,
    /// Lowest gross equity seen at any mark.
    pub trough_equity: f64,
    /// Largest peak-to-trough decline as a fraction of the peak.
    pub max_drawdown_fraction: f64,
}

/// Summarizes marked points; an empty series yields all zeros.
pub fn summarize_marks(points: &[MarkPoint]) -> MarkSummary {
    let first = points.first().map_or(0.0, |point| point.equity);
    let mut summary = MarkSummary {
        points: points.len(),
        start_equity: first,
        end_equity: first,
        peak_equity: first,
        trough_equity: first,
        max_drawdown_fraction: 0.0,
    };
    let mut running_peak = f64::MIN;
    for point in points {
        summary.end_equity = point.equity;
        summary.peak_equity = summary.peak_equity.max(point.equity);
        summary.trough_equity = summary.trough_equity.min(point.equity);
        running_peak = running_peak.max(point.equity);
        if running_peak > 0.0 {
            let drawdown = (running_peak - point.equity) / running_peak;
            summary.max_drawdown_fraction = summary.max_drawdown_fraction.max(drawdown);
        }
    }
    summary
}

fn check_mark_price(mark_price: f64) -> Result<(), EquityMarkError> {
    if mark_price.is_finite() && mark_price > 0.0 {
        Ok(())
    } else {
        Err(EquityMarkError::InvalidMarkPrice)
    }
}

fn check_exit_cost_bps(exit_cost_bps: f64) -> Result<(), EquityMarkError> {
    if exit_cost_bps.is_finite() && (0.0..10_000.0).contains(&exit_cost_bps) {
        Ok(())
    } else {
        Err(EquityMarkError::InvalidExitCostBps)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_close(actual: f64, expected: f64) {
        assert!(
            (actual - expected).abs() < 1e-9,
            "expected {expected}, got {actual}"
        );
    }

    #[test]
    fn flat_position_equity_is_cash_at_any_mark() {
        let position = MarkedPosition::flat(1_000.0).expect("valid flat position");
        assert!(position.is_flat());
        assert_close(position.equity(50_000.0).expect("valid mark"), 1_000.0);
        assert_close(
            position.liquidation_value(50_000.0, 15.0).expect("valid"),
            1_000.0,
        );
        assert_close(position.unrealized_pnl(50_000.0).expect("valid"), 0.0);
        assert_close(position.exposure_fraction(50_000.0).expect("valid"), 0.0);
    }

    #[test]
    fn long_position_marks_up_and_down_with_price() {
        // 400 cash left after buying 0.01 units at 60,000.
        let position = MarkedPosition::new(400.0, 0.01, 60_000.0).expect("valid position");
        assert_close(position.equity(60_000.0).expect("valid"), 1_000.0);
        assert_close(position.equity(66_000.0).expect("valid"), 1_060.0);
        assert_close(position.equity(54_000.0).expect("valid"), 940.0);
        assert_close(position.unrealized_pnl(66_000.0).expect("valid"), 60.0);
        assert_close(position.unrealized_pnl(54_000.0).expect("valid"), -60.0);
        assert_close(position.unrealized_return(66_000.0).expect("valid"), 0.1);
        assert_close(position.exposure_fraction(60_000.0).expect("valid"), 0.6);
        let risen = position.exposure_fraction(120_000.0).expect("valid");
        assert_close(risen, 1_200.0 / 1_600.0);
        assert!(risen > 0.6);
    }

    #[test]
    fn liquidation_value_deducts_exit_cost_from_proceeds_only() {
        let position = MarkedPosition::new(400.0, 0.01, 60_000.0).expect("valid position");
        // 15 bps on 600 of proceeds is 0.9; cash is untouched.
        assert_close(
            position.liquidation_value(60_000.0, 15.0).expect("valid"),
            999.1,
        );
        assert_close(
            position.liquidation_value(60_000.0, 0.0).expect("valid"),
            1_000.0,
        );
        // Sensitivity endpoint: 20 bps costs 1.2 on the same proceeds.
        assert_close(
            position.liquidation_value(60_000.0, 20.0).expect("valid"),
            998.8,
        );
    }

    #[test]
    fn invalid_inputs_are_rejected_not_panicked() {
        assert_eq!(
            MarkedPosition::new(-1.0, 0.0, 0.0),
            Err(EquityMarkError::InvalidCash)
        );
        assert_eq!(
            MarkedPosition::new(0.0, -0.5, 100.0),
            Err(EquityMarkError::InvalidQuantity)
        );
        assert_eq!(
            MarkedPosition::new(0.0, 1.0, 0.0),
            Err(EquityMarkError::InvalidEntryPrice)
        );
        assert_eq!(
            MarkedPosition::new(f64::NAN, 0.0, 0.0),
            Err(EquityMarkError::InvalidCash)
        );
        let position = MarkedPosition::new(400.0, 0.01, 60_000.0).expect("valid position");
        assert_eq!(position.equity(0.0), Err(EquityMarkError::InvalidMarkPrice));
        assert_eq!(
            position.equity(f64::INFINITY),
            Err(EquityMarkError::InvalidMarkPrice)
        );
        assert_eq!(
            position.liquidation_value(60_000.0, 10_000.0),
            Err(EquityMarkError::InvalidExitCostBps)
        );
        assert_eq!(
            position.liquidation_value(60_000.0, -5.0),
            Err(EquityMarkError::InvalidExitCostBps)
        );
    }

    #[test]
    fn mark_series_tracks_equity_bar_by_bar() {
        let position = MarkedPosition::new(400.0, 0.01, 60_000.0).expect("valid position");
        let marks = [(0, 60_000.0), (900_000, 63_000.0), (1_800_000, 57_000.0)];
        let points = mark_series(&position, &marks, 15.0).expect("valid marks");
        assert_eq!(points.len(), 3);
        assert_close(points[0].equity, 1_000.0);
        assert_close(points[1].equity, 1_030.0);
        assert_close(points[1].unrealized_pnl, 30.0);
        assert_close(points[2].equity, 970.0);
        assert_close(points[1].liquidation_value, 1_030.0 - 630.0 * 0.0015);
        assert_eq!(points[2].timestamp_ms, 1_800_000);
        let flat = MarkedPosition::flat(1_000.0).expect("valid flat position");
        let dup = [(1_000, 100.0), (1_000, 101.0)];
        assert_eq!(
            mark_series(&flat, &dup, 15.0),
            Err(EquityMarkError::MarksOutOfOrder)
        );
        let backwards = [(2_000, 100.0), (1_000, 101.0)];
        assert_eq!(
            mark_series(&flat, &backwards, 15.0),
            Err(EquityMarkError::MarksOutOfOrder)
        );
        let bad = [(0, -100.0)];
        assert_eq!(
            mark_series(&flat, &bad, 15.0),
            Err(EquityMarkError::InvalidMarkPrice)
        );
        assert!(mark_series(&flat, &[], 15.0)
            .expect("empty is valid")
            .is_empty());
    }

    #[test]
    fn summary_counts_open_position_drawdown() {
        let position = MarkedPosition::new(0.0, 1.0, 100.0).expect("valid position");
        let marks = [(0, 100.0), (1, 120.0), (2, 90.0), (3, 110.0)];
        let points = mark_series(&position, &marks, 15.0).expect("valid marks");
        let summary = summarize_marks(&points);
        assert_eq!(summary.points, 4);
        assert_close(summary.start_equity, 100.0);
        assert_close(summary.end_equity, 110.0);
        assert_close(summary.peak_equity, 120.0);
        assert_close(summary.trough_equity, 90.0);
        // Peak 120 to trough 90 while still holding: 25% marked drawdown,
        // invisible to a closed-trade-only curve.
        assert_close(summary.max_drawdown_fraction, 0.25);
        let empty = summarize_marks(&[]);
        assert_eq!(empty.points, 0);
        assert_close(empty.max_drawdown_fraction, 0.0);
    }
}
