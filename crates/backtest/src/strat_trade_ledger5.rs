//! Trade ledger for Step 5 strategy-depth walk-forward runs: records
//! closed long-only trades (entry/exit bar and price, exit reason,
//! per-side cost) and aggregates return bps, win/loss, holding bars,
//! streaks, and compounded net return. Signals fill at the next open;
//! this module only records fills — no signals, no orders. Costs apply
//! multiplicatively (`entry*(1+c)`, `exit*(1-c)`, `c = bps/10_000`).
//! Aggregates describe a recorded backtest, not a profitability claim;
//! the pass gate is the coordinator's OOS compounded-return check.

/// Why a position was closed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ExitReason {
    Signal,
    StopLoss,
    MaxHold,
    FoldEnd,
    RegimeExit,
}

/// Errors returned when recording trades.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LedgerError {
    InvalidPrice,
    ExitBeforeEntry,
    InvalidCost,
    AlreadyOpen,
    NotOpen,
}

fn valid_price(p: f64) -> bool {
    p.is_finite() && p > 0.0
}

/// One closed long trade. Prices are fills before costs;
/// `cost_bps_per_side` is fee + slippage combined, charged each side.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TradeRecord {
    pub entry_bar: usize,
    pub exit_bar: usize,
    pub entry_price: f64,
    pub exit_price: f64,
    pub cost_bps_per_side: f64,
    pub exit_reason: ExitReason,
}

impl TradeRecord {
    /// Creates a validated trade record.
    pub fn new(
        entry_bar: usize,
        exit_bar: usize,
        entry_price: f64,
        exit_price: f64,
        cost_bps_per_side: f64,
        exit_reason: ExitReason,
    ) -> Result<Self, LedgerError> {
        if !valid_price(entry_price) || !valid_price(exit_price) {
            return Err(LedgerError::InvalidPrice);
        }
        if exit_bar < entry_bar {
            return Err(LedgerError::ExitBeforeEntry);
        }
        if !cost_bps_per_side.is_finite() || cost_bps_per_side < 0.0 {
            return Err(LedgerError::InvalidCost);
        }
        Ok(Self {
            entry_bar,
            exit_bar,
            entry_price,
            exit_price,
            cost_bps_per_side,
            exit_reason,
        })
    }

    /// Bars held: `exit_bar - entry_bar` (same-bar round trip = 0).
    pub fn holding_bars(&self) -> usize {
        self.exit_bar - self.entry_bar
    }

    /// Gross return in basis points, before costs.
    pub fn gross_return_bps(&self) -> f64 {
        (self.exit_price / self.entry_price - 1.0) * 10_000.0
    }

    /// Net return in basis points after per-side costs.
    pub fn net_return_bps(&self) -> f64 {
        let c = self.cost_bps_per_side / 10_000.0;
        let eff_entry = self.entry_price * (1.0 + c);
        let eff_exit = self.exit_price * (1.0 - c);
        (eff_exit / eff_entry - 1.0) * 10_000.0
    }

    /// Cost drag in bps: gross minus net (>= 0).
    pub fn cost_drag_bps(&self) -> f64 {
        self.gross_return_bps() - self.net_return_bps()
    }

    /// True when net return is strictly positive.
    pub fn is_win(&self) -> bool {
        self.net_return_bps() > 0.0
    }

    /// True when net return is strictly negative.
    pub fn is_loss(&self) -> bool {
        self.net_return_bps() < 0.0
    }

    /// True when net return is exactly zero (win+loss+flat = count).
    pub fn is_flat(&self) -> bool {
        self.net_return_bps() == 0.0
    }
}

/// A position opened but not yet closed.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OpenPosition {
    pub entry_bar: usize,
    pub entry_price: f64,
}

/// Aggregates over closed trades. Win/loss/flat classify by net bps;
/// sums are not compounded, `compounded_net_return` is (fraction,
/// 0.05 = +5%, trades applied sequentially to unit equity — the Step 5
/// gate quantity). `profit_factor` is winning bps / |losing bps| and
/// is `None` with no losses. Averages over an empty set are 0.0;
/// undefined extrema are `None`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LedgerSummary {
    pub trade_count: usize,
    pub win_count: usize,
    pub loss_count: usize,
    pub flat_count: usize,
    pub win_rate: f64,
    pub gross_bps_sum: f64,
    pub net_bps_sum: f64,
    pub avg_net_bps: f64,
    pub median_net_bps: f64,
    pub avg_win_bps: f64,
    pub avg_loss_bps: f64,
    pub best_net_bps: Option<f64>,
    pub worst_net_bps: Option<f64>,
    pub profit_factor: Option<f64>,
    pub compounded_net_return: f64,
    pub total_holding_bars: usize,
    pub avg_holding_bars: f64,
    pub median_holding_bars: f64,
    pub min_holding_bars: Option<usize>,
    pub max_holding_bars: Option<usize>,
    pub longest_win_streak: usize,
    pub longest_loss_streak: usize,
}

/// Holding-period histogram (bars), bucketed around the 96-bar max-hold;
/// `over_96` is only reachable without a max-hold rule (e.g. MA trades).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct HoldingBuckets {
    pub up_to_4: usize,
    pub from_5_to_16: usize,
    pub from_17_to_48: usize,
    pub from_49_to_96: usize,
    pub over_96: usize,
}

impl HoldingBuckets {
    /// Total trades across all buckets.
    pub fn total(&self) -> usize {
        self.up_to_4 + self.from_5_to_16 + self.from_17_to_48 + self.from_49_to_96 + self.over_96
    }
}

/// Ordered ledger of closed trades plus at most one open position.
#[derive(Debug, Clone, Default)]
pub struct TradeLedger {
    trades: Vec<TradeRecord>,
    open: Option<OpenPosition>,
}

impl TradeLedger {
    /// Creates an empty ledger.
    pub fn new() -> Self {
        Self::default()
    }

    /// Opens a long position; fails if one is already open.
    pub fn open_position(&mut self, entry_bar: usize, entry_price: f64) -> Result<(), LedgerError> {
        if !valid_price(entry_price) {
            return Err(LedgerError::InvalidPrice);
        }
        if self.open.is_some() {
            return Err(LedgerError::AlreadyOpen);
        }
        self.open = Some(OpenPosition {
            entry_bar,
            entry_price,
        });
        Ok(())
    }

    /// Closes the open position, appends and returns the trade. On
    /// error the position stays open.
    pub fn close_position(
        &mut self,
        exit_bar: usize,
        exit_price: f64,
        cost_bps_per_side: f64,
        exit_reason: ExitReason,
    ) -> Result<TradeRecord, LedgerError> {
        let open = self.open.ok_or(LedgerError::NotOpen)?;
        let trade = TradeRecord::new(
            open.entry_bar,
            exit_bar,
            open.entry_price,
            exit_price,
            cost_bps_per_side,
            exit_reason,
        )?;
        self.open = None;
        self.trades.push(trade);
        Ok(trade)
    }

    /// Appends an already-constructed closed trade directly.
    pub fn record(&mut self, trade: TradeRecord) {
        self.trades.push(trade);
    }

    /// The currently open position, if any.
    pub fn open_position_ref(&self) -> Option<OpenPosition> {
        self.open
    }

    /// True while a position is open.
    pub fn is_open(&self) -> bool {
        self.open.is_some()
    }

    /// All closed trades, in recording order.
    pub fn trades(&self) -> &[TradeRecord] {
        &self.trades
    }

    /// Number of closed trades.
    pub fn len(&self) -> usize {
        self.trades.len()
    }

    /// True when no trade has been closed yet.
    pub fn is_empty(&self) -> bool {
        self.trades.is_empty()
    }

    /// Holding-period histogram over closed trades.
    pub fn holding_buckets(&self) -> HoldingBuckets {
        let mut b = HoldingBuckets::default();
        for trade in &self.trades {
            match trade.holding_bars() {
                0..=4 => b.up_to_4 += 1,
                5..=16 => b.from_5_to_16 += 1,
                17..=48 => b.from_17_to_48 += 1,
                49..=96 => b.from_49_to_96 += 1,
                _ => b.over_96 += 1,
            }
        }
        b
    }

    /// Aggregates closed trades; an open position is excluded
    /// (unrealized returns are not counted).
    pub fn summarize(&self) -> LedgerSummary {
        let n = self.trades.len();
        let mut nets: Vec<f64> = self.trades.iter().map(|t| t.net_return_bps()).collect();
        let mut holds: Vec<f64> = self
            .trades
            .iter()
            .map(|t| t.holding_bars() as f64)
            .collect();
        let win_bps: f64 = nets.iter().filter(|v| **v > 0.0).sum();
        let loss_bps: f64 = nets.iter().filter(|v| **v < 0.0).sum();
        let win_count = nets.iter().filter(|v| **v > 0.0).count();
        let loss_count = nets.iter().filter(|v| **v < 0.0).count();
        let net_bps_sum: f64 = nets.iter().sum();
        let total_holding: usize = self.trades.iter().map(|t| t.holding_bars()).sum();
        let equity: f64 = nets.iter().fold(1.0, |e, v| e * (1.0 + v / 10_000.0));
        let (mut cur_w, mut cur_l, mut long_w, mut long_l) = (0, 0, 0, 0);
        for &net in &nets {
            if net > 0.0 {
                cur_w += 1;
                cur_l = 0;
            } else if net < 0.0 {
                cur_l += 1;
                cur_w = 0;
            } else {
                cur_w = 0;
                cur_l = 0;
            }
            long_w = long_w.max(cur_w);
            long_l = long_l.max(cur_l);
        }
        let ratio = |num: f64, den: usize| if den == 0 { 0.0 } else { num / den as f64 };
        LedgerSummary {
            trade_count: n,
            win_count,
            loss_count,
            flat_count: n - win_count - loss_count,
            win_rate: ratio(win_count as f64, n),
            gross_bps_sum: self.trades.iter().map(|t| t.gross_return_bps()).sum(),
            net_bps_sum,
            avg_net_bps: ratio(net_bps_sum, n),
            median_net_bps: median(&mut nets),
            avg_win_bps: ratio(win_bps, win_count),
            avg_loss_bps: ratio(loss_bps, loss_count),
            best_net_bps: nets.iter().copied().reduce(f64::max),
            worst_net_bps: nets.iter().copied().reduce(f64::min),
            profit_factor: (loss_count > 0).then(|| win_bps / loss_bps.abs()),
            compounded_net_return: equity - 1.0,
            total_holding_bars: total_holding,
            avg_holding_bars: ratio(total_holding as f64, n),
            median_holding_bars: median(&mut holds),
            min_holding_bars: self.trades.iter().map(|t| t.holding_bars()).min(),
            max_holding_bars: self.trades.iter().map(|t| t.holding_bars()).max(),
            longest_win_streak: long_w,
            longest_loss_streak: long_l,
        }
    }
}

/// Median, sorting in place; empty yields 0.0. Inputs are finite by
/// construction; `total_cmp` keeps the sort total regardless.
fn median(values: &mut [f64]) -> f64 {
    if values.is_empty() {
        return 0.0;
    }
    values.sort_by(|a, b| a.total_cmp(b));
    let mid = values.len() / 2;
    if !values.len().is_multiple_of(2) {
        values[mid]
    } else {
        (values[mid - 1] + values[mid]) / 2.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approx(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    fn trade(entry: usize, exit: usize, ep: f64, xp: f64, cost: f64) -> TradeRecord {
        TradeRecord::new(entry, exit, ep, xp, cost, ExitReason::Signal).unwrap()
    }

    #[test]
    fn gross_and_net_bps_with_costs() {
        let t = trade(10, 26, 100.0, 102.0, 15.0); // +2%, 15 bps/side
        assert!(approx(t.gross_return_bps(), 200.0));
        let expected = (102.0 * 0.9985 / (100.0 * 1.0015) - 1.0) * 10_000.0;
        assert!(approx(t.net_return_bps(), expected));
        assert!(t.cost_drag_bps() > 29.0 && t.cost_drag_bps() < 31.0);
        assert_eq!(t.holding_bars(), 16);
        assert!(t.is_win() && !t.is_loss() && !t.is_flat());
    }

    #[test]
    fn validation_rejects_bad_inputs() {
        let r = ExitReason::Signal;
        assert_eq!(
            TradeRecord::new(5, 4, 100.0, 101.0, 15.0, r),
            Err(LedgerError::ExitBeforeEntry)
        );
        assert_eq!(
            TradeRecord::new(0, 1, 0.0, 101.0, 15.0, r),
            Err(LedgerError::InvalidPrice)
        );
        assert_eq!(
            TradeRecord::new(0, 1, 100.0, 101.0, -1.0, r),
            Err(LedgerError::InvalidCost)
        );
    }

    #[test]
    fn open_close_lifecycle_and_errors() {
        let mut ledger = TradeLedger::new();
        assert!(ledger.is_empty());
        assert_eq!(
            ledger.close_position(1, 101.0, 15.0, ExitReason::Signal),
            Err(LedgerError::NotOpen)
        );
        ledger.open_position(10, 100.0).unwrap();
        assert_eq!(
            ledger.open_position(11, 100.0),
            Err(LedgerError::AlreadyOpen)
        );
        assert_eq!(
            ledger.close_position(9, 101.0, 15.0, ExitReason::Signal),
            Err(LedgerError::ExitBeforeEntry)
        );
        assert!(ledger.is_open()); // failed close leaves it open
        let closed = ledger
            .close_position(20, 103.0, 15.0, ExitReason::MaxHold)
            .unwrap();
        assert_eq!(closed.holding_bars(), 10);
        assert!(!ledger.is_open() && ledger.len() == 1);
    }

    #[test]
    fn summary_aggregates_wins_losses_and_compounding() {
        let mut ledger = TradeLedger::new();
        ledger.record(trade(0, 10, 100.0, 110.0, 0.0)); // +1000 bps
        ledger.record(trade(20, 30, 100.0, 95.0, 0.0)); // -500 bps
        ledger.record(trade(40, 44, 100.0, 102.0, 0.0)); // +200 bps
        let s = ledger.summarize();
        assert_eq!((s.trade_count, s.win_count, s.loss_count), (3, 2, 1));
        assert!(approx(s.win_rate, 2.0 / 3.0) && approx(s.net_bps_sum, 700.0));
        assert!(approx(s.avg_net_bps, 700.0 / 3.0) && approx(s.median_net_bps, 200.0));
        assert!(approx(s.avg_win_bps, 600.0) && approx(s.avg_loss_bps, -500.0));
        assert!(approx(s.best_net_bps.unwrap(), 1000.0));
        assert!(approx(s.worst_net_bps.unwrap(), -500.0));
        assert!(approx(s.profit_factor.unwrap(), 2.4));
        assert!(approx(s.compounded_net_return, 0.0659)); // 1.1*0.95*1.02-1
        assert_eq!(s.total_holding_bars, 24);
        assert!(approx(s.avg_holding_bars, 8.0) && approx(s.median_holding_bars, 10.0));
        assert_eq!(
            (s.min_holding_bars, s.max_holding_bars),
            (Some(4), Some(10))
        );
    }

    #[test]
    fn empty_ledger_summary_is_zeroed() {
        let s = TradeLedger::new().summarize();
        assert_eq!(s.trade_count, 0);
        assert!(approx(s.win_rate, 0.0) && approx(s.compounded_net_return, 0.0));
        assert_eq!((s.best_net_bps, s.profit_factor), (None, None));
        assert_eq!(s.min_holding_bars, None);
    }

    #[test]
    fn streaks_buckets_and_exit_reasons() {
        let mut ledger = TradeLedger::new();
        for (i, xp) in [99.0, 98.0, 97.0, 101.0, 102.0].iter().enumerate() {
            let reason = if i < 3 {
                ExitReason::StopLoss
            } else {
                ExitReason::Signal
            };
            let hold = [2usize, 10, 30, 60, 120][i];
            let t = TradeRecord::new(i * 200, i * 200 + hold, 100.0, *xp, 0.0, reason).unwrap();
            ledger.record(t);
        }
        let s = ledger.summarize();
        assert_eq!((s.longest_loss_streak, s.longest_win_streak), (3, 2));
        let b = ledger.holding_buckets();
        assert_eq!(b.total(), 5);
        assert_eq!((b.up_to_4, b.from_5_to_16, b.from_17_to_48), (1, 1, 1));
        assert_eq!((b.from_49_to_96, b.over_96), (1, 1));
        assert_eq!(ledger.trades()[0].exit_reason, ExitReason::StopLoss);
    }

    #[test]
    fn cost_can_flip_a_small_win_to_a_loss() {
        let t = trade(0, 8, 100.0, 100.10, 15.0); // +10 bps gross
        assert!(t.gross_return_bps() > 0.0 && t.is_loss());
        assert!(trade(0, 5, 50.0, 50.0, 0.0).is_flat());
        let up = trade(0, 5, 50.0, 51.0, 0.0);
        assert!(approx(up.net_return_bps(), up.gross_return_bps()));
        let mut ledger = TradeLedger::new();
        ledger.record(trade(0, 8, 100.0, 101.0, 0.0));
        assert_eq!(ledger.summarize().profit_factor, None); // no losses
    }
}
