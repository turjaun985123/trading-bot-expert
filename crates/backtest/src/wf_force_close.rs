//! Force-close of an open long position at the final close, with cost.
//!
//! At the end of a walk-forward test fold (or the whole out-of-sample run)
//! a position may still be open because no exit signal fired. Leaving it
//! open would overstate the result: equity would be marked at the last
//! close as if the position could be sold for free. This module liquidates
//! any remaining long quantity at the final bar's close and charges the
//! same per-side cost as any other exit — by default a 10 bps fee plus
//! 5 bps slippage — so returns are realised net of exit cost and
//! comparable across the sensitivity sweep (0/5/10/15/20 bps per side).
//!
//! Conventions, matching the rest of Step 4: long-only (zero quantity is
//! flat and force-closing it is a free no-op); slippage moves the fill
//! against the seller, `fill = final_close * (1 - slippage_bps / 10_000)`;
//! the fee is charged on filled notional; entry cost is assumed already
//! paid, so realised PnL is `net_proceeds - quantity * entry_price`.
//! Accounting only — no claim about profitability.

/// Basis points in one whole unit (100% = 10_000 bps).
pub const BPS_PER_UNIT: f64 = 10_000.0;

/// Default fee charged on the forced exit, in basis points per side.
pub const DEFAULT_FEE_BPS_PER_SIDE: f64 = 10.0;

/// Default slippage assumed on the forced exit, in basis points per side.
pub const DEFAULT_SLIPPAGE_BPS_PER_SIDE: f64 = 5.0;

/// An open long position awaiting liquidation at the boundary.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OpenLong {
    /// Units held. Zero means flat; negative is rejected (long-only).
    pub quantity: f64,
    /// Average entry price per unit, before entry cost.
    pub entry_price: f64,
}

impl OpenLong {
    /// Creates an open long position.
    pub fn new(quantity: f64, entry_price: f64) -> Self {
        Self {
            quantity,
            entry_price,
        }
    }

    /// A flat position: nothing to close.
    pub fn flat() -> Self {
        Self {
            quantity: 0.0,
            entry_price: 0.0,
        }
    }

    /// Whether there is anything to liquidate.
    pub fn is_flat(&self) -> bool {
        self.quantity == 0.0
    }

    /// Mark-to-market value at `price`, before any exit cost.
    pub fn mark_value(&self, price: f64) -> f64 {
        self.quantity * price
    }
}

/// Why a force-close was refused instead of silently producing numbers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ForceCloseError {
    /// Final close was not a positive finite price.
    InvalidFinalClose,
    /// Quantity was negative or non-finite (long-only book).
    InvalidQuantity,
    /// Entry price was not positive and finite while quantity was open.
    InvalidEntryPrice,
    /// Fee or slippage bps was negative, non-finite, or at/above 100%.
    InvalidCostBps,
}

/// Outcome of liquidating (or finding nothing to liquidate) at the close.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ForceCloseResult {
    /// Whether a position was actually open and got closed.
    pub was_open: bool,
    /// Units sold (zero when flat).
    pub quantity: f64,
    /// Reference price: the final bar's close.
    pub reference_close: f64,
    /// Effective fill price after slippage.
    pub fill_price: f64,
    /// `quantity * fill_price`, before the fee.
    pub gross_proceeds: f64,
    /// Fee charged on the filled notional.
    pub fee_paid: f64,
    /// Value given up to slippage versus the reference close.
    pub slippage_cost: f64,
    /// Cash received: `gross_proceeds - fee_paid`.
    pub net_proceeds: f64,
    /// `net_proceeds - quantity * entry_price` (entry cost already paid).
    pub realized_pnl: f64,
    /// Exit cost vs marking at the close: `quantity * close - net`.
    pub total_exit_cost: f64,
}

impl ForceCloseResult {
    /// Cash balance after crediting the net proceeds.
    pub fn apply_to_cash(&self, cash: f64) -> f64 {
        cash + self.net_proceeds
    }
}

/// Force-close configuration: fee and slippage, each in bps per side.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ForceCloser {
    /// Fee in basis points, charged on filled notional.
    pub fee_bps_per_side: f64,
    /// Slippage in basis points, applied against the seller.
    pub slippage_bps_per_side: f64,
}

impl Default for ForceCloser {
    /// Step 4 default: 10 bps fee + 5 bps slippage per side.
    fn default() -> Self {
        Self {
            fee_bps_per_side: DEFAULT_FEE_BPS_PER_SIDE,
            slippage_bps_per_side: DEFAULT_SLIPPAGE_BPS_PER_SIDE,
        }
    }
}

impl ForceCloser {
    /// Creates a closer from explicit fee and slippage bps per side.
    pub fn new(fee_bps_per_side: f64, slippage_bps_per_side: f64) -> Self {
        Self {
            fee_bps_per_side,
            slippage_bps_per_side,
        }
    }

    /// Creates a closer from a total-cost-per-side figure, split in the
    /// default 2:1 fee-to-slippage ratio (sensitivity sweep levels).
    pub fn from_total_bps_per_side(total_bps_per_side: f64) -> Self {
        Self {
            fee_bps_per_side: total_bps_per_side * 2.0 / 3.0,
            slippage_bps_per_side: total_bps_per_side / 3.0,
        }
    }

    /// Total cost per side in basis points (fee + slippage).
    pub fn total_bps_per_side(&self) -> f64 {
        self.fee_bps_per_side + self.slippage_bps_per_side
    }

    /// Liquidates `position` at `final_close`, charging exit cost. A flat
    /// position is a free no-op; invalid inputs are refused, not clamped,
    /// so a bad fold boundary cannot fabricate equity.
    pub fn close(
        &self,
        position: OpenLong,
        final_close: f64,
    ) -> Result<ForceCloseResult, ForceCloseError> {
        force_close(
            position,
            final_close,
            self.fee_bps_per_side,
            self.slippage_bps_per_side,
        )
    }

    /// Equity after force-closing: `cash + net_proceeds`.
    pub fn equity_after_close(
        &self,
        cash: f64,
        position: OpenLong,
        final_close: f64,
    ) -> Result<f64, ForceCloseError> {
        Ok(self.close(position, final_close)?.apply_to_cash(cash))
    }
}

/// Liquidates `position` at `final_close` with the given per-side costs.
///
/// See the module docs for the exact fill, fee, and PnL conventions.
pub fn force_close(
    position: OpenLong,
    final_close: f64,
    fee_bps_per_side: f64,
    slippage_bps_per_side: f64,
) -> Result<ForceCloseResult, ForceCloseError> {
    if !final_close.is_finite() || final_close <= 0.0 {
        return Err(ForceCloseError::InvalidFinalClose);
    }
    if !position.quantity.is_finite() || position.quantity < 0.0 {
        return Err(ForceCloseError::InvalidQuantity);
    }
    for bps in [fee_bps_per_side, slippage_bps_per_side] {
        if !bps.is_finite() || bps < 0.0 || bps >= BPS_PER_UNIT {
            return Err(ForceCloseError::InvalidCostBps);
        }
    }
    if position.is_flat() {
        return Ok(ForceCloseResult {
            was_open: false,
            quantity: 0.0,
            reference_close: final_close,
            fill_price: final_close,
            gross_proceeds: 0.0,
            fee_paid: 0.0,
            slippage_cost: 0.0,
            net_proceeds: 0.0,
            realized_pnl: 0.0,
            total_exit_cost: 0.0,
        });
    }
    if !position.entry_price.is_finite() || position.entry_price <= 0.0 {
        return Err(ForceCloseError::InvalidEntryPrice);
    }

    let fill_price = final_close * (1.0 - slippage_bps_per_side / BPS_PER_UNIT);
    let gross_proceeds = position.quantity * fill_price;
    let fee_paid = gross_proceeds * fee_bps_per_side / BPS_PER_UNIT;
    let net_proceeds = gross_proceeds - fee_paid;
    let mark_value = position.mark_value(final_close);

    Ok(ForceCloseResult {
        was_open: true,
        quantity: position.quantity,
        reference_close: final_close,
        fill_price,
        gross_proceeds,
        fee_paid,
        slippage_cost: mark_value - gross_proceeds,
        net_proceeds,
        realized_pnl: net_proceeds - position.quantity * position.entry_price,
        total_exit_cost: mark_value - net_proceeds,
    })
}

/// Force-close with the Step 4 default cost: 10 bps fee + 5 bps slippage.
pub fn force_close_default(
    position: OpenLong,
    final_close: f64,
) -> Result<ForceCloseResult, ForceCloseError> {
    ForceCloser::default().close(position, final_close)
}

#[cfg(test)]
mod tests {
    use super::*;

    const EPS: f64 = 1e-9;

    fn assert_close(actual: f64, expected: f64) {
        assert!(
            (actual - expected).abs() < EPS,
            "expected {expected}, got {actual}"
        );
    }

    #[test]
    fn flat_position_is_a_free_no_op() {
        let result = force_close_default(OpenLong::flat(), 100.0).expect("flat closes");
        assert!(!result.was_open);
        assert_close(result.net_proceeds, 0.0);
        assert_close(result.fee_paid, 0.0);
        assert_close(result.total_exit_cost, 0.0);
        assert_close(result.apply_to_cash(1_000.0), 1_000.0);
    }

    #[test]
    fn default_cost_is_15_bps_per_side() {
        let closer = ForceCloser::default();
        assert_close(closer.fee_bps_per_side, 10.0);
        assert_close(closer.slippage_bps_per_side, 5.0);
        assert_close(closer.total_bps_per_side(), 15.0);
    }

    #[test]
    fn fill_fee_and_net_match_hand_arithmetic() {
        // 2 units, close 100: fill = 100 * (1 - 0.0005) = 99.95,
        // gross = 199.90, fee = 199.90 * 0.001 = 0.1999, net = 199.7001.
        let result = force_close_default(OpenLong::new(2.0, 90.0), 100.0).expect("closes");
        assert!(result.was_open);
        assert_close(result.fill_price, 99.95);
        assert_close(result.gross_proceeds, 199.90);
        assert_close(result.fee_paid, 0.1999);
        assert_close(result.net_proceeds, 199.7001);
        assert_close(result.slippage_cost, 0.10);
        assert_close(result.total_exit_cost, 0.2999);
        assert_close(result.realized_pnl, 199.7001 - 180.0);
    }

    #[test]
    fn zero_cost_recovers_the_full_mark_value() {
        let position = OpenLong::new(1.5, 80.0);
        let result = force_close(position, 120.0, 0.0, 0.0).expect("zero cost closes");
        assert_close(result.net_proceeds, position.mark_value(120.0));
        assert_close(result.total_exit_cost, 0.0);
        assert_close(result.realized_pnl, 60.0);
    }

    #[test]
    fn higher_cost_strictly_reduces_proceeds() {
        let position = OpenLong::new(1.0, 100.0);
        let mut previous = f64::INFINITY;
        for total_bps in [0.0, 5.0, 10.0, 15.0, 20.0] {
            let closer = ForceCloser::from_total_bps_per_side(total_bps);
            assert_close(closer.total_bps_per_side(), total_bps);
            let result = closer.close(position, 100.0).expect("sweep closes");
            assert!(result.net_proceeds < previous);
            assert!(result.net_proceeds <= 100.0);
            previous = result.net_proceeds;
        }
    }

    #[test]
    fn losing_position_realizes_a_loss_net_of_cost() {
        // Bought at 100, final close 90: PnL is worse than the -10 mark
        // loss because the exit cost is charged on top.
        let result = force_close_default(OpenLong::new(1.0, 100.0), 90.0).expect("closes");
        assert!(result.realized_pnl < -10.0);
        assert_close(result.realized_pnl, result.net_proceeds - 100.0);
    }

    #[test]
    fn equity_after_close_adds_net_proceeds_to_cash() {
        let closer = ForceCloser::default();
        let equity = closer
            .equity_after_close(500.0, OpenLong::new(1.0, 90.0), 100.0)
            .expect("equity computes");
        let result = closer
            .close(OpenLong::new(1.0, 90.0), 100.0)
            .expect("closes");
        assert_close(equity, 500.0 + result.net_proceeds);
        assert!(equity < 600.0);
    }

    #[test]
    fn invalid_inputs_are_refused() {
        let open = OpenLong::new(1.0, 100.0);
        assert_eq!(
            force_close_default(open, 0.0),
            Err(ForceCloseError::InvalidFinalClose)
        );
        assert_eq!(
            force_close_default(open, f64::NAN),
            Err(ForceCloseError::InvalidFinalClose)
        );
        let short = OpenLong::new(-1.0, 100.0);
        assert_eq!(
            force_close_default(short, 100.0),
            Err(ForceCloseError::InvalidQuantity)
        );
        let no_entry = OpenLong::new(1.0, 0.0);
        assert_eq!(
            force_close_default(no_entry, 100.0),
            Err(ForceCloseError::InvalidEntryPrice)
        );
        assert_eq!(
            force_close(open, 100.0, -1.0, 5.0),
            Err(ForceCloseError::InvalidCostBps)
        );
        assert_eq!(
            force_close(open, 100.0, 10.0, 10_000.0),
            Err(ForceCloseError::InvalidCostBps)
        );
    }
}
