//! Walk-forward fill price: next-open execution with direction-aware cost.
//!
//! No look-ahead rule: a signal formed on the close of bar `i` fills at
//! the open of bar `i + 1`, never at bar `i` prices. The per-side cost
//! (fee + slippage, Step 4 default 10 + 5 = 15 bps per side) is folded
//! into an *effective* fill price, adversely by direction:
//!
//! - entry (buy): `next_open * (1 + total_bps / 10_000)` — pays more;
//! - exit (sell): `next_open * (1 - total_bps / 10_000)` — receives less.
//!
//! Folding the fee into the price is an accounting convenience for the
//! long-only walk-forward engine: a round trip priced this way on both
//! legs carries both sides' costs exactly once. Callers must therefore
//! not apply a separate fee haircut on top of these prices, or costs
//! would be double-counted. This is a flat proportional model; it
//! ignores spread variation, partial fills, and market impact beyond
//! the stated slippage term, and makes no profitability claim.

/// Basis points in one whole unit (100% = 10_000 bps).
pub const BPS_PER_UNIT: f64 = 10_000.0;

/// Default fee per side, in basis points.
pub const DEFAULT_FEE_BPS_PER_SIDE: f64 = 10.0;

/// Default slippage per side, in basis points.
pub const DEFAULT_SLIPPAGE_BPS_PER_SIDE: f64 = 5.0;

/// Total-cost-per-side levels (bps) used by the sensitivity sweep.
pub const SENSITIVITY_TOTAL_BPS_PER_SIDE: [f64; 5] = [0.0, 5.0, 10.0, 15.0, 20.0];

/// Direction of a long-only fill: entry buy or exit sell.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FillSide {
    /// Buying to open a long position; cost raises the price paid.
    EntryBuy,
    /// Selling to close a long position; cost lowers proceeds.
    ExitSell,
}

impl FillSide {
    /// Sign of the adverse cost move: `+1.0` buy, `-1.0` sell.
    pub fn cost_sign(self) -> f64 {
        match self {
            FillSide::EntryBuy => 1.0,
            FillSide::ExitSell => -1.0,
        }
    }

    /// Whether this side opens a long position.
    pub fn is_entry(self) -> bool {
        matches!(self, FillSide::EntryBuy)
    }
}

/// A priced next-open fill with its cost breakdown.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WfFillPrice {
    /// Index of the bar whose close formed the signal.
    pub signal_index: usize,
    /// Index of the bar whose open priced the fill (`signal_index + 1`).
    pub fill_index: usize,
    /// Entry buy or exit sell.
    pub side: FillSide,
    /// Reference price before cost: the fill bar's open.
    pub next_open: f64,
    /// Fee component applied, in bps per side.
    pub fee_bps_per_side: f64,
    /// Slippage component applied, in bps per side.
    pub slippage_bps_per_side: f64,
    /// Effective price after direction-aware cost.
    pub effective_price: f64,
}

impl WfFillPrice {
    /// Combined fee + slippage, in bps per side.
    pub fn total_bps_per_side(&self) -> f64 {
        self.fee_bps_per_side + self.slippage_bps_per_side
    }

    /// Signed per-unit move caused by cost (positive buy, negative sell).
    pub fn cost_move_per_unit(&self) -> f64 {
        self.effective_price - self.next_open
    }

    /// Absolute per-unit cost; always non-negative for a valid fill.
    pub fn cost_per_unit(&self) -> f64 {
        self.cost_move_per_unit().abs()
    }

    /// Realised cost in bps of the reference open, signed by side.
    pub fn realised_cost_bps(&self) -> f64 {
        if self.next_open == 0.0 {
            return 0.0;
        }
        self.cost_move_per_unit() / self.next_open * BPS_PER_UNIT
    }
}

/// Whether a bps input is usable: finite and non-negative.
fn valid_bps(bps: f64) -> bool {
    bps.is_finite() && bps >= 0.0
}

/// Effective fill price for one side at a known next open.
///
/// Returns `None` when `next_open` is non-finite or non-positive, when
/// either cost component is negative or non-finite, or when the cost
/// would drive a sell price to zero or below (total >= 10_000 bps).
pub fn effective_fill_price(
    next_open: f64,
    side: FillSide,
    fee_bps_per_side: f64,
    slippage_bps_per_side: f64,
) -> Option<f64> {
    if !next_open.is_finite() || next_open <= 0.0 {
        return None;
    }
    if !valid_bps(fee_bps_per_side) || !valid_bps(slippage_bps_per_side) {
        return None;
    }
    let fraction = (fee_bps_per_side + slippage_bps_per_side) / BPS_PER_UNIT;
    let price = next_open * (1.0 + side.cost_sign() * fraction);
    if price.is_finite() && price > 0.0 {
        Some(price)
    } else {
        None
    }
}

/// Prices a signal at the next bar's open from a series of opens.
///
/// `opens` holds one open price per bar in time order. The signal bar's
/// own open is never used; only `opens[signal_index + 1]` prices the
/// fill. Returns `None` for a signal on the last bar (no next open),
/// an out-of-range index, or any input rejected by
/// [`effective_fill_price`].
pub fn fill_price_at_next_open(
    opens: &[f64],
    signal_index: usize,
    side: FillSide,
    fee_bps_per_side: f64,
    slippage_bps_per_side: f64,
) -> Option<WfFillPrice> {
    let fill_index = signal_index.checked_add(1)?;
    let next_open = *opens.get(fill_index)?;
    let effective_price =
        effective_fill_price(next_open, side, fee_bps_per_side, slippage_bps_per_side)?;
    Some(WfFillPrice {
        signal_index,
        fill_index,
        side,
        next_open,
        fee_bps_per_side,
        slippage_bps_per_side,
        effective_price,
    })
}

/// Fill price at the Step 4 default cost (10 bps fee + 5 bps slippage).
pub fn default_fill_price_at_next_open(
    opens: &[f64],
    signal_index: usize,
    side: FillSide,
) -> Option<WfFillPrice> {
    fill_price_at_next_open(
        opens,
        signal_index,
        side,
        DEFAULT_FEE_BPS_PER_SIDE,
        DEFAULT_SLIPPAGE_BPS_PER_SIDE,
    )
}

/// Net long round-trip return from effective entry and exit prices.
///
/// Both prices must already include their side's cost (entry buy above
/// its open, exit sell below its open), so no further haircut applies:
/// `exit_effective / entry_effective - 1`. Returns `None` for
/// non-finite or non-positive prices.
pub fn net_round_trip_return(entry_effective: f64, exit_effective: f64) -> Option<f64> {
    if !entry_effective.is_finite() || entry_effective <= 0.0 {
        return None;
    }
    if !exit_effective.is_finite() || exit_effective <= 0.0 {
        return None;
    }
    let net = exit_effective / entry_effective - 1.0;
    if net.is_finite() {
        Some(net)
    } else {
        None
    }
}

/// Gross open-to-open return needed to break even at a total cost.
///
/// With per-side fraction `c`, entry pays `E * (1 + c)` and exit
/// receives `X * (1 - c)`, so breakeven needs `X / E = (1 + c) / (1 - c)`.
/// At 15 bps per side that is about 30.05 bps of gross movement.
/// Returns `None` for invalid cost or total >= 10_000 bps.
pub fn breakeven_gross_return(total_bps_per_side: f64) -> Option<f64> {
    if !valid_bps(total_bps_per_side) {
        return None;
    }
    let fraction = total_bps_per_side / BPS_PER_UNIT;
    if fraction >= 1.0 {
        return None;
    }
    Some((1.0 + fraction) / (1.0 - fraction) - 1.0)
}

/// Effective prices across the sensitivity sweep for one next open.
///
/// One entry per level in [`SENSITIVITY_TOTAL_BPS_PER_SIDE`], treating
/// each level as the total per-side cost (fee + slippage combined).
/// Entries are `None` only when the reference open itself is invalid,
/// since every sweep level is far below 10_000 bps.
pub fn sensitivity_fill_prices(next_open: f64, side: FillSide) -> [Option<f64>; 5] {
    let mut prices = [None; 5];
    for (slot, total) in prices.iter_mut().zip(SENSITIVITY_TOTAL_BPS_PER_SIDE) {
        *slot = effective_fill_price(next_open, side, total, 0.0);
    }
    prices
}

#[cfg(test)]
mod tests {
    use super::*;

    const EPS: f64 = 1e-9;

    fn assert_close(actual: f64, expected: f64) {
        assert!(
            (actual - expected).abs() < EPS * expected.abs().max(1.0),
            "expected {expected}, got {actual}"
        );
    }

    #[test]
    fn entry_buy_pays_above_next_open() {
        let opens = [100.0, 110.0, 120.0];
        let fill = default_fill_price_at_next_open(&opens, 0, FillSide::EntryBuy)
            .expect("entry fill");
        assert_eq!(fill.signal_index, 0);
        assert_eq!(fill.fill_index, 1);
        assert_close(fill.next_open, 110.0);
        // 15 bps total: 110 * 1.0015 = 110.165, not signal bar's 100.
        assert_close(fill.effective_price, 110.165);
        assert_close(fill.total_bps_per_side(), 15.0);
        assert_close(fill.cost_per_unit(), 0.165);
        assert_close(fill.realised_cost_bps(), 15.0);
        assert!(fill.side.is_entry());
    }

    #[test]
    fn exit_sell_receives_below_next_open() {
        let opens = [100.0, 110.0, 120.0];
        let fill = default_fill_price_at_next_open(&opens, 1, FillSide::ExitSell)
            .expect("exit fill");
        assert_eq!(fill.fill_index, 2);
        // 120 * (1 - 0.0015) = 119.82.
        assert_close(fill.effective_price, 119.82);
        assert_close(fill.cost_move_per_unit(), -0.18);
        assert_close(fill.cost_per_unit(), 0.18);
        assert_close(fill.realised_cost_bps(), -15.0);
        assert!(!fill.side.is_entry());
    }

    #[test]
    fn fee_and_slippage_components_add() {
        // Split of the same 15 bps total must not change the price.
        let split = effective_fill_price(200.0, FillSide::EntryBuy, 10.0, 5.0)
            .expect("split cost");
        let combined = effective_fill_price(200.0, FillSide::EntryBuy, 15.0, 0.0)
            .expect("combined cost");
        assert_close(split, 200.3);
        assert_close(split, combined);
        let zero = effective_fill_price(200.0, FillSide::ExitSell, 0.0, 0.0)
            .expect("zero cost");
        assert_close(zero, 200.0);
    }

    #[test]
    fn last_bar_and_out_of_range_have_no_fill() {
        let opens = [100.0, 110.0];
        assert!(default_fill_price_at_next_open(&opens, 1, FillSide::EntryBuy).is_none());
        assert!(default_fill_price_at_next_open(&opens, 99, FillSide::ExitSell).is_none());
        assert!(default_fill_price_at_next_open(&[], 0, FillSide::EntryBuy).is_none());
        assert!(default_fill_price_at_next_open(&opens, usize::MAX, FillSide::EntryBuy).is_none());
    }

    #[test]
    fn invalid_inputs_are_rejected() {
        for bad_open in [0.0, -1.0, f64::NAN, f64::INFINITY] {
            assert!(effective_fill_price(bad_open, FillSide::EntryBuy, 10.0, 5.0).is_none());
        }
        for (fee, slip) in [(-1.0, 5.0), (10.0, f64::NAN), (f64::INFINITY, 0.0)] {
            assert!(effective_fill_price(100.0, FillSide::ExitSell, fee, slip).is_none());
        }
        // A sell at 100% total cost would price at zero: rejected.
        assert!(effective_fill_price(100.0, FillSide::ExitSell, 10_000.0, 0.0).is_none());
        let broken = [100.0, f64::NAN];
        assert!(default_fill_price_at_next_open(&broken, 0, FillSide::EntryBuy).is_none());
    }

    #[test]
    fn round_trip_charges_both_sides_once() {
        // Flat opens: buy 100.15, sell 99.85 at 15 bps per side.
        let entry = effective_fill_price(100.0, FillSide::EntryBuy, 10.0, 5.0)
            .expect("entry");
        let exit = effective_fill_price(100.0, FillSide::ExitSell, 10.0, 5.0).expect("exit");
        let net = net_round_trip_return(entry, exit).expect("net return");
        assert_close(net, 99.85 / 100.15 - 1.0);
        assert!(net < 0.0, "flat trade must lose the round-trip cost");
        assert!(net_round_trip_return(0.0, exit).is_none());
        assert!(net_round_trip_return(entry, f64::NAN).is_none());
    }

    #[test]
    fn breakeven_matches_effective_prices() {
        let gross = breakeven_gross_return(15.0).expect("breakeven");
        // (1.0015 / 0.9985) - 1 = 0.003004507...
        assert_close(gross, 0.003_004_506_760_140_302);
        let entry =
            effective_fill_price(100.0, FillSide::EntryBuy, 10.0, 5.0).expect("entry");
        let exit_open = 100.0 * (1.0 + gross);
        let exit = effective_fill_price(exit_open, FillSide::ExitSell, 10.0, 5.0)
            .expect("exit");
        assert_close(net_round_trip_return(entry, exit).expect("net"), 0.0);
        assert_close(breakeven_gross_return(0.0).expect("zero"), 0.0);
        assert!(breakeven_gross_return(-5.0).is_none());
        assert!(breakeven_gross_return(10_000.0).is_none());
    }

    #[test]
    fn sensitivity_prices_move_adversely_with_cost() {
        let buys = sensitivity_fill_prices(100.0, FillSide::EntryBuy);
        let sells = sensitivity_fill_prices(100.0, FillSide::ExitSell);
        let expected_buys = [100.0, 100.05, 100.10, 100.15, 100.20];
        let expected_sells = [100.0, 99.95, 99.90, 99.85, 99.80];
        for index in 0..5 {
            assert_close(buys[index].expect("buy price"), expected_buys[index]);
            assert_close(sells[index].expect("sell price"), expected_sells[index]);
        }
        let bad = sensitivity_fill_prices(f64::NAN, FillSide::EntryBuy);
        assert!(bad.iter().all(Option::is_none));
    }
}
