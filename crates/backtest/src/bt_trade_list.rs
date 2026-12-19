//! Pairing backtest entry and exit fills into a list of closed trades.
//!
//! A backtest engine typically produces a stream of fills: an entry fill
//! opens (or adds to) a position and a later exit fill closes some or all
//! of it. This module turns that stream into round-trip [`Trade`] records
//! carrying gross and net profit/loss, allocated fees, and the holding
//! period measured in bars, which is the natural unit for a bar-based
//! strategy such as a moving-average crossover on a fixed timeframe.
//!
//! Conventions:
//!
//! * Pairing is first-in, first-out (FIFO) per position side: an exit
//!   fill consumes the oldest still-open entry lot of the same side
//!   first. A partial exit therefore produces one [`Trade`] per lot it
//!   touches, and a partial entry remainder stays open.
//! * A position flip must be expressed as two fills (an exit closing the
//!   old side, then an entry opening the new side). Exit quantity beyond
//!   the open quantity of that side is reported as unmatched rather than
//!   silently opening an opposite position.
//! * Fees are allocated proportionally to quantity, so the fees of the
//!   trades produced from one fill always sum back to that fill's fee
//!   (up to floating-point dust).
//! * Fills are processed in bar order, then timestamp order, then input
//!   order, so a mildly out-of-order input still pairs sensibly. Two
//!   fills on the same bar keep their input order, which lets a same-bar
//!   entry-then-exit produce a zero-bar holding period.
//! * Malformed fills (non-finite or non-positive price or quantity,
//!   negative or non-finite fee) are skipped and counted, never panicked
//!   on. Empty input yields an empty report.
//!
//! The module is pure logic: standard library only, no network, no file
//! access, and no credentials. It describes historical simulated fills
//! only and makes no claim about future performance.

/// Quantity below this is treated as fully consumed floating-point dust.
pub const QTY_EPSILON: f64 = 1e-12;

/// Net profit/loss within this distance of zero counts as breakeven.
pub const PNL_EPSILON: f64 = 1e-12;

/// Whether a fill opens/adds to a position or closes/reduces one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FillKind {
    /// Opens a new lot or adds to an existing position.
    Entry,
    /// Closes or reduces an existing position.
    Exit,
}

impl FillKind {
    /// Short lowercase label: `"entry"` or `"exit"`.
    pub fn as_str(&self) -> &'static str {
        match self {
            FillKind::Entry => "entry",
            FillKind::Exit => "exit",
        }
    }

    /// Returns `true` for an entry fill.
    pub fn is_entry(&self) -> bool {
        matches!(self, FillKind::Entry)
    }

    /// Returns `true` for an exit fill.
    pub fn is_exit(&self) -> bool {
        matches!(self, FillKind::Exit)
    }
}

/// Direction of the position a fill belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PositionSide {
    /// Bought first, sold later; profits when price rises.
    Long,
    /// Sold first, bought back later; profits when price falls.
    Short,
}

impl PositionSide {
    /// Short lowercase label: `"long"` or `"short"`.
    pub fn as_str(&self) -> &'static str {
        match self {
            PositionSide::Long => "long",
            PositionSide::Short => "short",
        }
    }

    /// Returns `true` for a long position.
    pub fn is_long(&self) -> bool {
        matches!(self, PositionSide::Long)
    }

    /// Returns `true` for a short position.
    pub fn is_short(&self) -> bool {
        matches!(self, PositionSide::Short)
    }

    /// Profit sign multiplier: `+1.0` long, `-1.0` short, so that gross
    /// profit/loss is `sign * (exit_price - entry_price) * qty`.
    pub fn sign(&self) -> f64 {
        match self {
            PositionSide::Long => 1.0,
            PositionSide::Short => -1.0,
        }
    }
}

/// One simulated fill produced by a backtest engine.
///
/// `bar_index` is the index of the bar the fill is attributed to (for
/// example the bar whose open the fill executed at) and is what holding
/// periods are measured in. `timestamp_ms` is carried through to the
/// resulting trade for reporting; it does not affect pairing beyond
/// ordering fills that share a bar.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Fill {
    /// Entry or exit.
    pub kind: FillKind,
    /// Direction of the position this fill belongs to.
    pub side: PositionSide,
    /// Index of the bar the fill executed on.
    pub bar_index: usize,
    /// Fill time in milliseconds since the epoch (informational).
    pub timestamp_ms: i64,
    /// Executed price per unit, in account currency.
    pub price: f64,
    /// Executed quantity, in units of the traded instrument.
    pub qty: f64,
    /// Fee charged for this fill, in account currency.
    pub fee: f64,
}

impl Fill {
    /// Creates a fill from its parts.
    pub fn new(
        kind: FillKind,
        side: PositionSide,
        bar_index: usize,
        timestamp_ms: i64,
        price: f64,
        qty: f64,
        fee: f64,
    ) -> Self {
        Self {
            kind,
            side,
            bar_index,
            timestamp_ms,
            price,
            qty,
            fee,
        }
    }

    /// Creates a long entry fill (a buy opening or adding to a long).
    pub fn entry_long(bar_index: usize, timestamp_ms: i64, price: f64, qty: f64, fee: f64) -> Self {
        Self::new(
            FillKind::Entry,
            PositionSide::Long,
            bar_index,
            timestamp_ms,
            price,
            qty,
            fee,
        )
    }

    /// Creates a long exit fill (a sell closing or reducing a long).
    pub fn exit_long(bar_index: usize, timestamp_ms: i64, price: f64, qty: f64, fee: f64) -> Self {
        Self::new(
            FillKind::Exit,
            PositionSide::Long,
            bar_index,
            timestamp_ms,
            price,
            qty,
            fee,
        )
    }

    /// Creates a short entry fill (a sell opening or adding to a short).
    pub fn entry_short(
        bar_index: usize,
        timestamp_ms: i64,
        price: f64,
        qty: f64,
        fee: f64,
    ) -> Self {
        Self::new(
            FillKind::Entry,
            PositionSide::Short,
            bar_index,
            timestamp_ms,
            price,
            qty,
            fee,
        )
    }

    /// Creates a short exit fill (a buy closing or reducing a short).
    pub fn exit_short(bar_index: usize, timestamp_ms: i64, price: f64, qty: f64, fee: f64) -> Self {
        Self::new(
            FillKind::Exit,
            PositionSide::Short,
            bar_index,
            timestamp_ms,
            price,
            qty,
            fee,
        )
    }

    /// Returns `true` when price and quantity are finite and positive
    /// and the fee is finite and non-negative.
    pub fn is_valid(&self) -> bool {
        self.price.is_finite()
            && self.price > 0.0
            && self.qty.is_finite()
            && self.qty > 0.0
            && self.fee.is_finite()
            && self.fee >= 0.0
    }

    /// Notional value of the fill, `price * qty`, or zero when that
    /// product is not finite.
    pub fn notional(&self) -> f64 {
        finite_or_zero(self.price * self.qty)
    }
}

/// An entry lot that has not been fully closed yet.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OpenLot {
    /// Direction of the open position.
    pub side: PositionSide,
    /// Bar index of the entry fill.
    pub entry_bar: usize,
    /// Timestamp of the entry fill, in milliseconds since the epoch.
    pub entry_timestamp_ms: i64,
    /// Entry price per unit.
    pub entry_price: f64,
    /// Quantity still open from this lot.
    pub qty_remaining: f64,
    /// Entry fee not yet allocated to a closed trade.
    pub fee_remaining: f64,
}

impl OpenLot {
    /// Bars held so far if the lot were closed on `bar_index`.
    pub fn holding_bars_at(&self, bar_index: usize) -> usize {
        bar_index.saturating_sub(self.entry_bar)
    }

    /// Entry notional still open, `entry_price * qty_remaining`.
    pub fn notional_remaining(&self) -> f64 {
        finite_or_zero(self.entry_price * self.qty_remaining)
    }

    /// Net unrealized profit/loss at `mark_price`, after the unallocated
    /// entry fee but before any exit fee. Returns `None` for a
    /// non-finite or non-positive mark price.
    pub fn net_unrealized_pnl(&self, mark_price: f64) -> Option<f64> {
        if !mark_price.is_finite() || mark_price <= 0.0 {
            return None;
        }
        let gross = self.side.sign() * (mark_price - self.entry_price) * self.qty_remaining;
        Some(finite_or_zero(gross - self.fee_remaining))
    }
}

/// One closed round trip: an entry lot (or part of one) matched with an
/// exit fill (or part of one).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Trade {
    /// Direction of the trade.
    pub side: PositionSide,
    /// Bar index of the entry fill.
    pub entry_bar: usize,
    /// Bar index of the exit fill.
    pub exit_bar: usize,
    /// Holding period in bars, `exit_bar - entry_bar` (saturating).
    pub holding_bars: usize,
    /// Timestamp of the entry fill, in milliseconds since the epoch.
    pub entry_timestamp_ms: i64,
    /// Timestamp of the exit fill, in milliseconds since the epoch.
    pub exit_timestamp_ms: i64,
    /// Holding period in milliseconds (saturating, never negative for
    /// fills processed in order).
    pub duration_ms: i64,
    /// Entry price per unit.
    pub entry_price: f64,
    /// Exit price per unit.
    pub exit_price: f64,
    /// Quantity closed by this trade.
    pub qty: f64,
    /// Profit/loss before fees, in account currency.
    pub gross_pnl: f64,
    /// Entry fee allocated to this trade.
    pub entry_fee: f64,
    /// Exit fee allocated to this trade.
    pub exit_fee: f64,
    /// Total fees allocated to this trade, `entry_fee + exit_fee`.
    pub fees: f64,
    /// Profit/loss after fees, `gross_pnl - fees`.
    pub net_pnl: f64,
    /// Net profit/loss as a fraction of entry notional
    /// (`0.01` means +1% on the entry notional).
    pub net_return_frac: f64,
}

impl Trade {
    /// Entry notional, `entry_price * qty`.
    pub fn entry_notional(&self) -> f64 {
        finite_or_zero(self.entry_price * self.qty)
    }

    /// Returns `true` when net profit/loss is above the breakeven band.
    pub fn is_win(&self) -> bool {
        self.net_pnl > PNL_EPSILON
    }

    /// Returns `true` when net profit/loss is below the breakeven band.
    pub fn is_loss(&self) -> bool {
        self.net_pnl < -PNL_EPSILON
    }

    /// Returns `true` when net profit/loss is within the breakeven band.
    pub fn is_breakeven(&self) -> bool {
        self.net_pnl.abs() <= PNL_EPSILON
    }
}

/// Aggregate summary over a slice of closed trades.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct TradeListSummary {
    /// Number of closed trades.
    pub trade_count: usize,
    /// Trades with net profit above the breakeven band.
    pub wins: usize,
    /// Trades with net profit below the breakeven band.
    pub losses: usize,
    /// Trades within the breakeven band.
    pub breakevens: usize,
    /// Win rate as a fraction of all trades (`0.0` when there are none).
    pub win_rate: f64,
    /// Sum of gross profit/loss over all trades.
    pub total_gross_pnl: f64,
    /// Sum of allocated fees over all trades.
    pub total_fees: f64,
    /// Sum of net profit/loss over all trades.
    pub total_net_pnl: f64,
    /// Mean net profit/loss per trade (`0.0` when there are none).
    pub avg_net_pnl: f64,
    /// Mean holding period in bars (`0.0` when there are none).
    pub avg_holding_bars: f64,
    /// Shortest holding period in bars (`0` when there are none).
    pub min_holding_bars: usize,
    /// Longest holding period in bars (`0` when there are none).
    pub max_holding_bars: usize,
}

/// Result of pairing a fill stream: the closed trades plus everything
/// that did not pair, so nothing is silently dropped.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct PairingReport {
    /// Closed trades in the order their exits were processed.
    pub trades: Vec<Trade>,
    /// Entry lots still open at the end of the stream, oldest first.
    pub open_lots: Vec<OpenLot>,
    /// Exit fills that had quantity left over with no matching open lot.
    pub unmatched_exit_fills: usize,
    /// Total exit quantity that could not be matched to an open lot.
    pub unmatched_exit_qty: f64,
    /// Fills skipped because they were malformed (see [`Fill::is_valid`]).
    pub ignored_invalid_fills: usize,
}

impl PairingReport {
    /// Number of closed trades.
    pub fn len(&self) -> usize {
        self.trades.len()
    }

    /// Returns `true` when no trade was closed.
    pub fn is_empty(&self) -> bool {
        self.trades.is_empty()
    }

    /// Returns `true` when no position remains open.
    pub fn is_flat(&self) -> bool {
        self.open_lots.is_empty()
    }

    /// Total quantity still open across all lots.
    pub fn open_qty(&self) -> f64 {
        self.open_lots
            .iter()
            .map(|lot| lot.qty_remaining)
            .sum::<f64>()
    }

    /// Quantity still open on one side.
    pub fn open_qty_for(&self, side: PositionSide) -> f64 {
        self.open_lots
            .iter()
            .filter(|lot| lot.side == side)
            .map(|lot| lot.qty_remaining)
            .sum::<f64>()
    }

    /// Aggregate summary of the closed trades.
    pub fn summary(&self) -> TradeListSummary {
        summarize_trades(&self.trades)
    }
}

/// Returns `value` when it is finite, otherwise `0.0`, so one overflowed
/// product cannot poison a whole report with infinity or NaN.
pub fn finite_or_zero(value: f64) -> f64 {
    if value.is_finite() {
        value
    } else {
        0.0
    }
}

/// Builds the closed trade for `qty` units of `lot` closed by `exit`,
/// with `entry_fee` and `exit_fee` already allocated to this quantity.
pub fn build_trade(lot: &OpenLot, exit: &Fill, qty: f64, entry_fee: f64, exit_fee: f64) -> Trade {
    let gross_pnl = finite_or_zero(lot.side.sign() * (exit.price - lot.entry_price) * qty);
    let fees = finite_or_zero(entry_fee + exit_fee);
    let net_pnl = finite_or_zero(gross_pnl - fees);
    let entry_notional = lot.entry_price * qty;
    let net_return_frac = if entry_notional.is_finite() && entry_notional > 0.0 {
        finite_or_zero(net_pnl / entry_notional)
    } else {
        0.0
    };
    Trade {
        side: lot.side,
        entry_bar: lot.entry_bar,
        exit_bar: exit.bar_index,
        holding_bars: exit.bar_index.saturating_sub(lot.entry_bar),
        entry_timestamp_ms: lot.entry_timestamp_ms,
        exit_timestamp_ms: exit.timestamp_ms,
        duration_ms: exit.timestamp_ms.saturating_sub(lot.entry_timestamp_ms),
        entry_price: lot.entry_price,
        exit_price: exit.price,
        qty,
        gross_pnl,
        entry_fee,
        exit_fee,
        fees,
        net_pnl,
        net_return_frac,
    }
}

/// Pairs entry and exit fills into closed trades, FIFO per side.
///
/// See the module documentation for the pairing, fee-allocation, and
/// malformed-input conventions. This function never panics, including
/// on empty input.
pub fn pair_fills(fills: &[Fill]) -> PairingReport {
    let mut report = PairingReport::default();

    // Stable order: bar, then timestamp, then original position, so two
    // fills on the same bar keep the order the engine emitted them in.
    let mut ordered: Vec<(usize, Fill)> = fills.iter().copied().enumerate().collect();
    ordered.sort_by(|a, b| {
        (a.1.bar_index, a.1.timestamp_ms, a.0).cmp(&(b.1.bar_index, b.1.timestamp_ms, b.0))
    });

    let mut lots: Vec<OpenLot> = Vec::new();
    for (_, fill) in ordered {
        if !fill.is_valid() {
            report.ignored_invalid_fills = report.ignored_invalid_fills.saturating_add(1);
            continue;
        }
        match fill.kind {
            FillKind::Entry => lots.push(OpenLot {
                side: fill.side,
                entry_bar: fill.bar_index,
                entry_timestamp_ms: fill.timestamp_ms,
                entry_price: fill.price,
                qty_remaining: fill.qty,
                fee_remaining: fill.fee,
            }),
            FillKind::Exit => close_with_exit(&mut lots, &fill, &mut report),
        }
    }

    report.open_lots = lots;
    report
}

/// Consumes open lots of the exit's side, oldest first, appending one
/// trade per lot touched and accounting for any unmatched remainder.
pub fn close_with_exit(lots: &mut Vec<OpenLot>, exit: &Fill, report: &mut PairingReport) {
    let mut exit_remaining = exit.qty;
    while exit_remaining > QTY_EPSILON {
        let Some(index) = lots.iter().position(|lot| lot.side == exit.side) else {
            break;
        };
        let lot = lots[index];
        let take = exit_remaining.min(lot.qty_remaining);
        // Allocate fees proportionally to the quantity taken from each
        // side, so partial closes split a fill's fee without loss.
        let entry_fee = if lot.qty_remaining > QTY_EPSILON {
            finite_or_zero(lot.fee_remaining * (take / lot.qty_remaining))
        } else {
            0.0
        };
        let exit_fee = finite_or_zero(exit.fee * (take / exit.qty));
        report
            .trades
            .push(build_trade(&lot, exit, take, entry_fee, exit_fee));

        exit_remaining -= take;
        let updated = OpenLot {
            qty_remaining: lot.qty_remaining - take,
            fee_remaining: finite_or_zero(lot.fee_remaining - entry_fee),
            ..lot
        };
        if updated.qty_remaining <= QTY_EPSILON {
            lots.remove(index);
        } else {
            lots[index] = updated;
        }
    }
    if exit_remaining > QTY_EPSILON {
        report.unmatched_exit_fills = report.unmatched_exit_fills.saturating_add(1);
        report.unmatched_exit_qty = finite_or_zero(report.unmatched_exit_qty + exit_remaining);
    }
}

/// Aggregates closed trades into counts, totals, and holding-period
/// statistics. Empty input yields a zeroed summary.
pub fn summarize_trades(trades: &[Trade]) -> TradeListSummary {
    let mut summary = TradeListSummary {
        trade_count: trades.len(),
        ..TradeListSummary::default()
    };
    if trades.is_empty() {
        return summary;
    }
    let mut holding_total: usize = 0;
    summary.min_holding_bars = usize::MAX;
    for trade in trades {
        if trade.is_win() {
            summary.wins = summary.wins.saturating_add(1);
        } else if trade.is_loss() {
            summary.losses = summary.losses.saturating_add(1);
        } else {
            summary.breakevens = summary.breakevens.saturating_add(1);
        }
        summary.total_gross_pnl = finite_or_zero(summary.total_gross_pnl + trade.gross_pnl);
        summary.total_fees = finite_or_zero(summary.total_fees + trade.fees);
        summary.total_net_pnl = finite_or_zero(summary.total_net_pnl + trade.net_pnl);
        holding_total = holding_total.saturating_add(trade.holding_bars);
        summary.min_holding_bars = summary.min_holding_bars.min(trade.holding_bars);
        summary.max_holding_bars = summary.max_holding_bars.max(trade.holding_bars);
    }
    let count = trades.len() as f64;
    summary.win_rate = summary.wins as f64 / count;
    summary.avg_net_pnl = finite_or_zero(summary.total_net_pnl / count);
    summary.avg_holding_bars = holding_total as f64 / count;
    summary
}

#[cfg(test)]
mod tests {
    use super::*;

    pub fn assert_close(actual: f64, expected: f64) {
        assert!(
            (actual - expected).abs() < 1e-9,
            "expected {expected}, got {actual}"
        );
    }

    #[test]
    fn long_round_trip_pnl_fees_and_holding_bars() {
        // Enter 2 units at 100 on bar 10, exit at 110 on bar 25.
        let fills = [
            Fill::entry_long(10, 1_000, 100.0, 2.0, 0.20),
            Fill::exit_long(25, 16_000, 110.0, 2.0, 0.22),
        ];
        let report = pair_fills(&fills);
        assert_eq!(report.len(), 1);
        assert!(report.is_flat());
        assert_eq!(report.unmatched_exit_fills, 0);
        let trade = report.trades[0];
        assert_eq!(trade.side, PositionSide::Long);
        assert_eq!(trade.entry_bar, 10);
        assert_eq!(trade.exit_bar, 25);
        assert_eq!(trade.holding_bars, 15);
        assert_eq!(trade.duration_ms, 15_000);
        assert_close(trade.gross_pnl, 20.0);
        assert_close(trade.fees, 0.42);
        assert_close(trade.net_pnl, 19.58);
        assert_close(trade.net_return_frac, 19.58 / 200.0);
        assert!(trade.is_win());
    }

    #[test]
    fn short_round_trip_profits_when_price_falls() {
        let fills = [
            Fill::entry_short(0, 0, 50.0, 4.0, 0.0),
            Fill::exit_short(3, 3_000, 45.0, 4.0, 0.0),
        ];
        let report = pair_fills(&fills);
        assert_eq!(report.len(), 1);
        let trade = report.trades[0];
        assert_eq!(trade.holding_bars, 3);
        assert_close(trade.gross_pnl, 20.0);
        assert_close(trade.net_pnl, 20.0);
        // The mirror image (price rising against the short) loses.
        let losing = [
            Fill::entry_short(0, 0, 50.0, 4.0, 0.0),
            Fill::exit_short(3, 3_000, 55.0, 4.0, 0.0),
        ];
        let losing_report = pair_fills(&losing);
        assert_close(losing_report.trades[0].net_pnl, -20.0);
        assert!(losing_report.trades[0].is_loss());
    }

    #[test]
    fn partial_exit_consumes_oldest_lot_first() {
        // Two entries, then one exit covering the first lot and half of
        // the second: FIFO must close bar 0 before bar 5.
        let fills = [
            Fill::entry_long(0, 0, 100.0, 1.0, 0.10),
            Fill::entry_long(5, 5_000, 120.0, 1.0, 0.12),
            Fill::exit_long(9, 9_000, 130.0, 1.5, 0.15),
        ];
        let report = pair_fills(&fills);
        assert_eq!(report.len(), 2);
        let first = report.trades[0];
        assert_eq!(first.entry_bar, 0);
        assert_eq!(first.holding_bars, 9);
        assert_close(first.qty, 1.0);
        assert_close(first.gross_pnl, 30.0);
        assert_close(first.entry_fee, 0.10);
        assert_close(first.exit_fee, 0.10);
        let second = report.trades[1];
        assert_eq!(second.entry_bar, 5);
        assert_eq!(second.holding_bars, 4);
        assert_close(second.qty, 0.5);
        assert_close(second.gross_pnl, 5.0);
        assert_close(second.entry_fee, 0.06);
        assert_close(second.exit_fee, 0.05);
        // Half of the second lot is still open with half its fee left.
        assert_eq!(report.open_lots.len(), 1);
        assert_close(report.open_qty(), 0.5);
        assert_close(report.open_qty_for(PositionSide::Long), 0.5);
        assert_close(report.open_qty_for(PositionSide::Short), 0.0);
        assert_close(report.open_lots[0].fee_remaining, 0.06);
    }

    #[test]
    fn unmatched_exit_and_open_lot_are_reported_not_dropped() {
        // Exit larger than the open long, plus a short that never closes.
        let fills = [
            Fill::entry_long(0, 0, 100.0, 1.0, 0.0),
            Fill::entry_short(1, 1_000, 200.0, 3.0, 0.30),
            Fill::exit_long(2, 2_000, 90.0, 2.5, 0.0),
        ];
        let report = pair_fills(&fills);
        assert_eq!(report.len(), 1);
        assert_close(report.trades[0].net_pnl, -10.0);
        assert_eq!(report.unmatched_exit_fills, 1);
        assert_close(report.unmatched_exit_qty, 1.5);
        assert!(!report.is_flat());
        assert_eq!(report.open_lots.len(), 1);
        let lot = report.open_lots[0];
        assert_eq!(lot.side, PositionSide::Short);
        assert_eq!(lot.holding_bars_at(11), 10);
        assert_close(lot.notional_remaining(), 600.0);
        // Mark at 190: +10 per unit on 3 units, minus the 0.30 fee.
        assert_close(lot.net_unrealized_pnl(190.0).unwrap_or(0.0), 29.70);
        assert!(lot.net_unrealized_pnl(f64::NAN).is_none());
    }

    #[test]
    fn empty_and_malformed_input_never_panics() {
        let empty = pair_fills(&[]);
        assert!(empty.is_empty());
        assert!(empty.is_flat());
        assert_eq!(empty.summary(), TradeListSummary::default());

        let fills = [
            Fill::entry_long(0, 0, f64::NAN, 1.0, 0.0),
            Fill::entry_long(0, 0, 100.0, 0.0, 0.0),
            Fill::entry_long(0, 0, -5.0, 1.0, 0.0),
            Fill::exit_long(1, 1_000, 110.0, 1.0, -0.5),
            Fill::exit_long(1, 1_000, 110.0, 1.0, 0.0),
        ];
        let report = pair_fills(&fills);
        assert!(report.is_empty());
        assert_eq!(report.ignored_invalid_fills, 4);
        // The one valid exit has nothing to close.
        assert_eq!(report.unmatched_exit_fills, 1);
        assert_close(report.unmatched_exit_qty, 1.0);
    }

    #[test]
    fn out_of_order_fills_pair_by_bar_and_same_bar_keeps_order() {
        // Exit listed before its entry in the slice, but on a later bar.
        let fills = [
            Fill::exit_long(8, 8_000, 120.0, 1.0, 0.0),
            Fill::entry_long(2, 2_000, 100.0, 1.0, 0.0),
        ];
        let report = pair_fills(&fills);
        assert_eq!(report.len(), 1);
        assert_eq!(report.trades[0].holding_bars, 6);
        assert_close(report.trades[0].net_pnl, 20.0);

        // Same-bar entry then exit: zero holding bars, breakeven at the
        // same price with no fees.
        let same_bar = [
            Fill::entry_long(4, 4_000, 100.0, 1.0, 0.0),
            Fill::exit_long(4, 4_500, 100.0, 1.0, 0.0),
        ];
        let same_bar_report = pair_fills(&same_bar);
        assert_eq!(same_bar_report.len(), 1);
        assert_eq!(same_bar_report.trades[0].holding_bars, 0);
        assert!(same_bar_report.trades[0].is_breakeven());
    }

    #[test]
    fn summary_aggregates_wins_losses_and_holding() {
        let fills = [
            Fill::entry_long(0, 0, 100.0, 1.0, 0.0),
            Fill::exit_long(10, 10_000, 130.0, 1.0, 0.0),
            Fill::entry_long(20, 20_000, 100.0, 1.0, 1.0),
            Fill::exit_long(24, 24_000, 90.0, 1.0, 1.0),
            Fill::entry_long(30, 30_000, 100.0, 1.0, 0.0),
            Fill::exit_long(36, 36_000, 100.0, 1.0, 0.0),
        ];
        let report = pair_fills(&fills);
        let summary = report.summary();
        assert_eq!(summary.trade_count, 3);
        assert_eq!(summary.wins, 1);
        assert_eq!(summary.losses, 1);
        assert_eq!(summary.breakevens, 1);
        assert_close(summary.win_rate, 1.0 / 3.0);
        assert_close(summary.total_gross_pnl, 20.0);
        assert_close(summary.total_fees, 2.0);
        assert_close(summary.total_net_pnl, 18.0);
        assert_close(summary.avg_net_pnl, 6.0);
        assert_close(summary.avg_holding_bars, 20.0 / 3.0);
        assert_eq!(summary.min_holding_bars, 4);
        assert_eq!(summary.max_holding_bars, 10);
    }
}
