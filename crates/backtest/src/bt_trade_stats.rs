//! Aggregate trade statistics for backtest results.
//!
//! This module summarises a sequence of closed trades into the counts,
//! totals, averages, ratios, streaks, and dispersion measures that a
//! backtest report typically shows: win/loss/breakeven counts, win rate,
//! gross and net profit/loss, profit factor, expectancy, average and
//! extreme wins and losses, median and standard deviation of per-trade
//! profit/loss, consecutive win/loss streaks, a long/short breakdown,
//! fees, holding durations, and per-trade returns.
//!
//! Conventions:
//!
//! * [`TradeRecord::pnl`] is gross profit/loss before fees, in account
//!   currency. Net profit/loss is `pnl - fees` and is what win/loss
//!   classification and most aggregates use.
//! * [`TradeRecord::fees`] is a non-negative cost; negative or
//!   non-finite fee values are treated as zero.
//! * A trade whose `pnl` is NaN or infinite is skipped entirely and
//!   counted in [`TradeStats::skipped_non_finite`], so one corrupt
//!   record cannot poison every aggregate with NaN.
//! * Ratios that are undefined for the input (for example profit factor
//!   when there are no losing trades) are `None` rather than infinity
//!   or a fabricated number.
//! * Empty input yields a zeroed [`TradeStats`]; nothing here panics.
//!
//! The module is fully standalone: standard library only, no network,
//! no credentials, and no assumptions about any particular market or
//! venue. It describes historical simulated trades only and makes no
//! claim about future performance.

/// Direction of a closed trade.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TradeSide {
    /// Bought first, sold later; profits when price rises.
    Long,
    /// Sold first, bought back later; profits when price falls.
    Short,
}

impl TradeSide {
    /// Short lowercase label: `"long"` or `"short"`.
    pub fn as_str(&self) -> &'static str {
        match self {
            TradeSide::Long => "long",
            TradeSide::Short => "short",
        }
    }

    /// Returns `true` for a long trade.
    pub fn is_long(&self) -> bool {
        matches!(self, TradeSide::Long)
    }

    /// Returns `true` for a short trade.
    pub fn is_short(&self) -> bool {
        matches!(self, TradeSide::Short)
    }
}

/// One closed trade, as produced by a backtest engine.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TradeRecord {
    /// Gross profit/loss before fees, in account currency.
    pub pnl: f64,
    /// Total fees and commissions paid for this trade (non-negative).
    pub fees: f64,
    /// How long the position was held, in seconds.
    pub duration_secs: u64,
    /// Direction the trade was taken in.
    pub side: TradeSide,
    /// Return on capital committed to the trade, in percent
    /// (for example `2.5` means +2.5%).
    pub return_pct: f64,
}

impl TradeRecord {
    /// Creates a trade record from all of its fields.
    pub fn new(pnl: f64, fees: f64, duration_secs: u64, side: TradeSide, return_pct: f64) -> Self {
        TradeRecord {
            pnl,
            fees,
            duration_secs,
            side,
            return_pct,
        }
    }

    /// Creates a long trade with no fees, duration, or return recorded.
    pub fn long(pnl: f64) -> Self {
        TradeRecord::new(pnl, 0.0, 0, TradeSide::Long, 0.0)
    }

    /// Creates a short trade with no fees, duration, or return recorded.
    pub fn short(pnl: f64) -> Self {
        TradeRecord::new(pnl, 0.0, 0, TradeSide::Short, 0.0)
    }

    /// Fees actually charged: negative or non-finite values count as 0.
    pub fn sanitized_fees(&self) -> f64 {
        if self.fees.is_finite() && self.fees > 0.0 {
            self.fees
        } else {
            0.0
        }
    }

    /// Net profit/loss after fees. May be non-finite if `pnl` is.
    pub fn net_pnl(&self) -> f64 {
        self.pnl - self.sanitized_fees()
    }

    /// Returns `true` when the trade made money after fees.
    pub fn is_win(&self) -> bool {
        self.net_pnl() > 0.0
    }

    /// Returns `true` when the trade lost money after fees.
    pub fn is_loss(&self) -> bool {
        self.net_pnl() < 0.0
    }

    /// Returns `true` when net profit/loss is exactly zero.
    pub fn is_breakeven(&self) -> bool {
        self.net_pnl() == 0.0
    }
}

/// Aggregate statistics over a sequence of closed trades.
///
/// All monetary aggregates are computed from net profit/loss (after
/// fees) unless the field name says otherwise. See the module docs for
/// the handling of empty input, non-finite records, and undefined
/// ratios.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TradeStats {
    /// Number of trades included in the aggregates.
    pub total_trades: usize,
    /// Trades with positive net profit/loss.
    pub wins: usize,
    /// Trades with negative net profit/loss.
    pub losses: usize,
    /// Trades with exactly zero net profit/loss.
    pub breakevens: usize,
    /// Records skipped because their `pnl` was NaN or infinite.
    pub skipped_non_finite: usize,
    /// Included trades taken long.
    pub long_trades: usize,
    /// Included trades taken short.
    pub short_trades: usize,
    /// Winning long trades.
    pub long_wins: usize,
    /// Winning short trades.
    pub short_wins: usize,
    /// Sum of net profit over winning trades (non-negative).
    pub gross_profit: f64,
    /// Sum of net losses as a positive magnitude (non-negative).
    pub gross_loss: f64,
    /// Sum of net profit/loss over all included trades.
    pub net_pnl: f64,
    /// Sum of fees over all included trades.
    pub total_fees: f64,
    /// Mean net profit/loss per trade; 0 when there are no trades.
    pub average_pnl: f64,
    /// Median net profit/loss per trade; 0 when there are no trades.
    pub median_pnl: f64,
    /// Population variance of net profit/loss per trade.
    pub variance_pnl: f64,
    /// Population standard deviation of net profit/loss per trade.
    pub std_dev_pnl: f64,
    /// Mean net profit of winning trades, if any.
    pub avg_win: Option<f64>,
    /// Mean net profit/loss of losing trades (negative), if any.
    pub avg_loss: Option<f64>,
    /// Largest single net win; 0 when there are no wins.
    pub largest_win: f64,
    /// Largest single net loss (most negative); 0 when there are none.
    pub largest_loss: f64,
    /// Fraction of included trades that won, in `0.0..=1.0`.
    pub win_rate: f64,
    /// Fraction of included trades that lost, in `0.0..=1.0`.
    pub loss_rate: f64,
    /// `gross_profit / gross_loss`; `None` when there are no losses.
    pub profit_factor: Option<f64>,
    /// `avg_win / |avg_loss|`; `None` without both wins and losses.
    pub payoff_ratio: Option<f64>,
    /// Expected net profit/loss per trade (same value as
    /// [`TradeStats::average_pnl`], named for report readability).
    pub expectancy: f64,
    /// Longest run of consecutive winning trades, in input order.
    pub max_consecutive_wins: usize,
    /// Longest run of consecutive losing trades, in input order.
    pub max_consecutive_losses: usize,
    /// Signed streak at the end of the sequence: positive for a run of
    /// wins, negative for a run of losses, 0 after a breakeven trade
    /// or when there are no trades.
    pub current_streak: i64,
    /// Sum of holding durations, saturating at `u64::MAX`.
    pub total_duration_secs: u64,
    /// Mean holding duration in seconds; 0 when there are no trades.
    pub avg_duration_secs: f64,
    /// Mean per-trade return in percent (non-finite returns count 0).
    pub avg_return_pct: f64,
    /// Best per-trade return in percent; 0 when there are no trades.
    pub best_return_pct: f64,
    /// Worst per-trade return in percent; 0 when there are no trades.
    pub worst_return_pct: f64,
}

impl TradeStats {
    /// The zeroed statistics produced for empty input.
    pub fn empty() -> Self {
        TradeStats {
            total_trades: 0,
            wins: 0,
            losses: 0,
            breakevens: 0,
            skipped_non_finite: 0,
            long_trades: 0,
            short_trades: 0,
            long_wins: 0,
            short_wins: 0,
            gross_profit: 0.0,
            gross_loss: 0.0,
            net_pnl: 0.0,
            total_fees: 0.0,
            average_pnl: 0.0,
            median_pnl: 0.0,
            variance_pnl: 0.0,
            std_dev_pnl: 0.0,
            avg_win: None,
            avg_loss: None,
            largest_win: 0.0,
            largest_loss: 0.0,
            win_rate: 0.0,
            loss_rate: 0.0,
            profit_factor: None,
            payoff_ratio: None,
            expectancy: 0.0,
            max_consecutive_wins: 0,
            max_consecutive_losses: 0,
            current_streak: 0,
            total_duration_secs: 0,
            avg_duration_secs: 0.0,
            avg_return_pct: 0.0,
            best_return_pct: 0.0,
            worst_return_pct: 0.0,
        }
    }

    /// Returns `true` when no trades were included.
    pub fn is_empty(&self) -> bool {
        self.total_trades == 0
    }

    /// Win rate as a percentage in `0.0..=100.0`.
    pub fn win_rate_pct(&self) -> f64 {
        self.win_rate * 100.0
    }

    /// Win rate among long trades, in `0.0..=1.0`; 0 if none were long.
    pub fn long_win_rate(&self) -> f64 {
        rate(self.long_wins, self.long_trades)
    }

    /// Win rate among short trades, in `0.0..=1.0`; 0 if none were short.
    pub fn short_win_rate(&self) -> f64 {
        rate(self.short_wins, self.short_trades)
    }

    /// One-line human-readable summary for logs and CLI reports.
    pub fn summary_line(&self) -> String {
        let profit_factor = match self.profit_factor {
            Some(value) => format!("{value:.2}"),
            None => "n/a".to_string(),
        };
        format!(
            "trades={} wins={} losses={} breakevens={} win_rate={:.1}% \
             net_pnl={:.2} gross_profit={:.2} gross_loss={:.2} \
             profit_factor={} expectancy={:.2} fees={:.2}",
            self.total_trades,
            self.wins,
            self.losses,
            self.breakevens,
            self.win_rate_pct(),
            self.net_pnl,
            self.gross_profit,
            self.gross_loss,
            profit_factor,
            self.expectancy,
            self.total_fees,
        )
    }
}

impl Default for TradeStats {
    fn default() -> Self {
        TradeStats::empty()
    }
}

/// `part / whole` as a fraction, or 0 when `whole` is 0.
pub fn rate(part: usize, whole: usize) -> f64 {
    if whole == 0 {
        0.0
    } else {
        part as f64 / whole as f64
    }
}

/// Computes aggregate statistics over `trades`, in input order.
///
/// Order matters only for the streak fields; every other aggregate is
/// order-independent. Records with non-finite `pnl` are skipped and
/// counted, never propagated into the totals.
pub fn compute_trade_stats(trades: &[TradeRecord]) -> TradeStats {
    let mut stats = TradeStats::empty();
    let mut net_pnls: Vec<f64> = Vec::with_capacity(trades.len());
    let mut return_sum = 0.0_f64;
    let mut win_streak = 0_usize;
    let mut loss_streak = 0_usize;

    for trade in trades {
        if !trade.pnl.is_finite() {
            stats.skipped_non_finite = stats.skipped_non_finite.saturating_add(1);
            continue;
        }
        let net = trade.net_pnl();
        net_pnls.push(net);
        stats.total_trades = stats.total_trades.saturating_add(1);
        stats.net_pnl += net;
        stats.total_fees += trade.sanitized_fees();
        stats.total_duration_secs = stats
            .total_duration_secs
            .saturating_add(trade.duration_secs);

        let ret = if trade.return_pct.is_finite() {
            trade.return_pct
        } else {
            0.0
        };
        return_sum += ret;
        if stats.total_trades == 1 || ret > stats.best_return_pct {
            stats.best_return_pct = ret;
        }
        if stats.total_trades == 1 || ret < stats.worst_return_pct {
            stats.worst_return_pct = ret;
        }

        match trade.side {
            TradeSide::Long => {
                stats.long_trades = stats.long_trades.saturating_add(1);
                if net > 0.0 {
                    stats.long_wins = stats.long_wins.saturating_add(1);
                }
            }
            TradeSide::Short => {
                stats.short_trades = stats.short_trades.saturating_add(1);
                if net > 0.0 {
                    stats.short_wins = stats.short_wins.saturating_add(1);
                }
            }
        }

        if net > 0.0 {
            stats.wins = stats.wins.saturating_add(1);
            stats.gross_profit += net;
            if net > stats.largest_win {
                stats.largest_win = net;
            }
            win_streak = win_streak.saturating_add(1);
            loss_streak = 0;
            stats.max_consecutive_wins = stats.max_consecutive_wins.max(win_streak);
            stats.current_streak = win_streak as i64;
        } else if net < 0.0 {
            stats.losses = stats.losses.saturating_add(1);
            stats.gross_loss += -net;
            if net < stats.largest_loss {
                stats.largest_loss = net;
            }
            loss_streak = loss_streak.saturating_add(1);
            win_streak = 0;
            stats.max_consecutive_losses = stats.max_consecutive_losses.max(loss_streak);
            stats.current_streak = -(loss_streak as i64);
        } else {
            stats.breakevens = stats.breakevens.saturating_add(1);
            win_streak = 0;
            loss_streak = 0;
            stats.current_streak = 0;
        }
    }

    if stats.total_trades == 0 {
        return stats;
    }

    let count = stats.total_trades as f64;
    stats.average_pnl = stats.net_pnl / count;
    stats.expectancy = stats.average_pnl;
    stats.median_pnl = median(&net_pnls);
    stats.variance_pnl = population_variance(&net_pnls, stats.average_pnl);
    stats.std_dev_pnl = stats.variance_pnl.sqrt();
    stats.win_rate = rate(stats.wins, stats.total_trades);
    stats.loss_rate = rate(stats.losses, stats.total_trades);
    stats.avg_win = if stats.wins > 0 {
        Some(stats.gross_profit / stats.wins as f64)
    } else {
        None
    };
    stats.avg_loss = if stats.losses > 0 {
        Some(-stats.gross_loss / stats.losses as f64)
    } else {
        None
    };
    stats.profit_factor = if stats.gross_loss > 0.0 {
        Some(stats.gross_profit / stats.gross_loss)
    } else {
        None
    };
    stats.payoff_ratio = match (stats.avg_win, stats.avg_loss) {
        (Some(win), Some(loss)) if loss < 0.0 => Some(win / -loss),
        _ => None,
    };
    stats.avg_duration_secs = stats.total_duration_secs as f64 / count;
    stats.avg_return_pct = return_sum / count;
    stats
}

/// Computes statistics from bare net profit/loss values.
///
/// Each value becomes a fee-free long trade with no duration or return
/// recorded, which is convenient for tests and quick what-if checks.
/// Non-finite values are skipped and counted, as in
/// [`compute_trade_stats`].
pub fn compute_stats_from_pnls(pnls: &[f64]) -> TradeStats {
    let trades: Vec<TradeRecord> = pnls.iter().map(|pnl| TradeRecord::long(*pnl)).collect();
    compute_trade_stats(&trades)
}

/// Median of a slice; 0 for empty input. Non-finite values are ignored
/// by callers, but sort order here is still total and panic-free.
pub fn median(values: &[f64]) -> f64 {
    if values.is_empty() {
        return 0.0;
    }
    let mut sorted: Vec<f64> = values.to_vec();
    sorted.sort_by(|a, b| a.total_cmp(b));
    let mid = sorted.len() / 2;
    if sorted.len() % 2 == 1 {
        sorted[mid]
    } else {
        sorted[mid - 1] / 2.0 + sorted[mid] / 2.0
    }
}

/// Population variance of `values` around a precomputed `mean`.
/// Returns 0 for empty input.
pub fn population_variance(values: &[f64], mean: f64) -> f64 {
    if values.is_empty() {
        return 0.0;
    }
    let squared: f64 = values
        .iter()
        .map(|value| {
            let delta = value - mean;
            delta * delta
        })
        .sum();
    squared / values.len() as f64
}

/// Incremental collector for trades, for engines that close trades one
/// at a time and only need the aggregates at the end (or at checkpoints).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TradeStatsAccumulator {
    /// Trades collected so far, in arrival order.
    pub trades: Vec<TradeRecord>,
}

impl TradeStatsAccumulator {
    /// Creates an empty accumulator.
    pub fn new() -> Self {
        TradeStatsAccumulator { trades: Vec::new() }
    }

    /// Creates an accumulator pre-sized for `capacity` trades.
    pub fn with_capacity(capacity: usize) -> Self {
        TradeStatsAccumulator {
            trades: Vec::with_capacity(capacity),
        }
    }

    /// Records one closed trade.
    pub fn push(&mut self, trade: TradeRecord) {
        self.trades.push(trade);
    }

    /// Records one fee-free long trade from its net profit/loss.
    pub fn push_pnl(&mut self, pnl: f64) {
        self.trades.push(TradeRecord::long(pnl));
    }

    /// Records every trade from a slice, preserving order.
    pub fn extend_from_slice(&mut self, trades: &[TradeRecord]) {
        self.trades.extend_from_slice(trades);
    }

    /// Appends another accumulator's trades after this one's.
    pub fn merge(&mut self, other: &TradeStatsAccumulator) {
        self.trades.extend_from_slice(&other.trades);
    }

    /// Number of trades collected, including any non-finite records
    /// that [`TradeStatsAccumulator::stats`] will skip.
    pub fn len(&self) -> usize {
        self.trades.len()
    }

    /// Returns `true` when nothing has been collected yet.
    pub fn is_empty(&self) -> bool {
        self.trades.is_empty()
    }

    /// Drops all collected trades.
    pub fn clear(&mut self) {
        self.trades.clear();
    }

    /// Computes statistics over the trades collected so far, without
    /// consuming the accumulator.
    pub fn stats(&self) -> TradeStats {
        compute_trade_stats(&self.trades)
    }

    /// Consumes the accumulator and computes its final statistics.
    pub fn into_stats(self) -> TradeStats {
        compute_trade_stats(&self.trades)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approx(actual: f64, expected: f64) -> bool {
        (actual - expected).abs() < 1e-9
    }

    #[test]
    fn empty_input_yields_zeroed_stats() {
        let stats = compute_trade_stats(&[]);
        assert!(stats.is_empty());
        assert_eq!(stats.total_trades, 0);
        assert!(approx(stats.net_pnl, 0.0));
        assert!(approx(stats.win_rate, 0.0));
        assert_eq!(stats.profit_factor, None);
        assert_eq!(stats.avg_win, None);
        assert_eq!(stats.current_streak, 0);
        assert!(stats.summary_line().contains("trades=0"));
    }

    #[test]
    fn mixed_trades_aggregate_correctly() {
        // Net pnls after fees: +95, -55, +50, 0, -20.
        let trades = [
            TradeRecord::new(100.0, 5.0, 3600, TradeSide::Long, 2.0),
            TradeRecord::new(-50.0, 5.0, 1800, TradeSide::Long, -1.0),
            TradeRecord::new(50.0, 0.0, 600, TradeSide::Short, 1.0),
            TradeRecord::new(5.0, 5.0, 60, TradeSide::Short, 0.0),
            TradeRecord::new(-20.0, 0.0, 120, TradeSide::Short, -0.5),
        ];
        let stats = compute_trade_stats(&trades);
        assert_eq!(stats.total_trades, 5);
        assert_eq!(stats.wins, 2);
        assert_eq!(stats.losses, 2);
        assert_eq!(stats.breakevens, 1);
        assert!(approx(stats.gross_profit, 145.0));
        assert!(approx(stats.gross_loss, 75.0));
        assert!(approx(stats.net_pnl, 70.0));
        assert!(approx(stats.total_fees, 15.0));
        assert!(approx(stats.average_pnl, 14.0));
        assert!(approx(stats.expectancy, 14.0));
        assert!(approx(stats.median_pnl, 0.0));
        assert!(approx(stats.win_rate, 0.4));
        assert!(approx(stats.win_rate_pct(), 40.0));
        assert!(approx(stats.profit_factor.unwrap_or(0.0), 145.0 / 75.0));
        assert!(approx(stats.avg_win.unwrap_or(0.0), 72.5));
        assert!(approx(stats.avg_loss.unwrap_or(0.0), -37.5));
        assert!(approx(stats.payoff_ratio.unwrap_or(0.0), 72.5 / 37.5));
        assert!(approx(stats.largest_win, 95.0));
        assert!(approx(stats.largest_loss, -55.0));
        assert_eq!(stats.long_trades, 2);
        assert_eq!(stats.short_trades, 3);
        assert!(approx(stats.long_win_rate(), 0.5));
        assert!(approx(stats.short_win_rate(), 1.0 / 3.0));
        assert_eq!(stats.total_duration_secs, 6180);
        assert!(approx(stats.avg_duration_secs, 6180.0 / 5.0));
        assert!(approx(stats.avg_return_pct, 0.3));
        assert!(approx(stats.best_return_pct, 2.0));
        assert!(approx(stats.worst_return_pct, -1.0));
        assert_eq!(stats.current_streak, -1);
    }

    #[test]
    fn all_wins_have_no_profit_factor_or_avg_loss() {
        let stats = compute_stats_from_pnls(&[10.0, 20.0, 30.0]);
        assert_eq!(stats.wins, 3);
        assert_eq!(stats.losses, 0);
        assert!(approx(stats.win_rate, 1.0));
        assert_eq!(stats.profit_factor, None);
        assert_eq!(stats.payoff_ratio, None);
        assert_eq!(stats.avg_loss, None);
        assert!(approx(stats.avg_win.unwrap_or(0.0), 20.0));
        assert!(approx(stats.median_pnl, 20.0));
        assert_eq!(stats.max_consecutive_wins, 3);
        assert_eq!(stats.current_streak, 3);
        assert!(stats.summary_line().contains("profit_factor=n/a"));
    }

    #[test]
    fn all_losses_and_streaks_are_tracked() {
        let stats = compute_stats_from_pnls(&[5.0, 5.0, -1.0, -2.0, -3.0, 0.0, -4.0]);
        assert_eq!(stats.max_consecutive_wins, 2);
        assert_eq!(stats.max_consecutive_losses, 3);
        // Breakeven resets the streak, then one loss follows.
        assert_eq!(stats.current_streak, -1);
        assert_eq!(stats.breakevens, 1);
        assert!(approx(stats.net_pnl, 0.0));
        assert!(approx(stats.profit_factor.unwrap_or(0.0), 1.0));
    }

    #[test]
    fn non_finite_pnl_is_skipped_not_propagated() {
        let trades = [
            TradeRecord::long(10.0),
            TradeRecord::long(f64::NAN),
            TradeRecord::long(f64::INFINITY),
            TradeRecord::new(-4.0, f64::NAN, 10, TradeSide::Long, f64::NAN),
        ];
        let stats = compute_trade_stats(&trades);
        assert_eq!(stats.total_trades, 2);
        assert_eq!(stats.skipped_non_finite, 2);
        assert!(approx(stats.net_pnl, 6.0));
        assert!(approx(stats.total_fees, 0.0));
        assert!(approx(stats.avg_return_pct, 0.0));
        assert!(stats.net_pnl.is_finite());
    }

    #[test]
    fn median_and_variance_helpers() {
        assert!(approx(median(&[]), 0.0));
        assert!(approx(median(&[3.0]), 3.0));
        assert!(approx(median(&[4.0, 1.0, 3.0, 2.0]), 2.5));
        assert!(approx(population_variance(&[], 0.0), 0.0));
        // Values 2, 4, 6 around mean 4: (4 + 0 + 4) / 3.
        assert!(approx(
            population_variance(&[2.0, 4.0, 6.0], 4.0),
            8.0 / 3.0
        ));
        let stats = compute_stats_from_pnls(&[2.0, 4.0, 6.0]);
        assert!(approx(stats.std_dev_pnl, (8.0_f64 / 3.0).sqrt()));
    }

    #[test]
    fn accumulator_collects_merges_and_finishes() {
        let mut acc = TradeStatsAccumulator::with_capacity(4);
        assert!(acc.is_empty());
        acc.push(TradeRecord::short(30.0));
        acc.push_pnl(-10.0);
        let mut other = TradeStatsAccumulator::new();
        other.extend_from_slice(&[TradeRecord::long(20.0)]);
        acc.merge(&other);
        assert_eq!(acc.len(), 3);
        let stats = acc.stats();
        assert_eq!(stats.total_trades, 3);
        assert!(approx(stats.net_pnl, 40.0));
        assert_eq!(stats.short_trades, 1);
        assert_eq!(stats.long_trades, 2);
        acc.clear();
        assert!(acc.is_empty());
        assert!(acc.into_stats().is_empty());
    }

    #[test]
    fn side_labels_and_record_classification() {
        assert_eq!(TradeSide::Long.as_str(), "long");
        assert_eq!(TradeSide::Short.as_str(), "short");
        assert!(TradeSide::Long.is_long());
        assert!(TradeSide::Short.is_short());
        // Fees can turn a gross win into a net loss.
        let trade = TradeRecord::new(3.0, 5.0, 0, TradeSide::Long, 0.0);
        assert!(trade.is_loss());
        assert!(!trade.is_win());
        assert!(!trade.is_breakeven());
        assert!(approx(rate(1, 0), 0.0));
        assert!(approx(rate(1, 4), 0.25));
    }
}
