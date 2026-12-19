//! Equity curve construction from closed trades.
//!
//! An equity curve is the running account value as trades close: it starts
//! at the initial equity and steps by each trade's net profit or loss
//! (realized PnL minus fees). This module builds that curve from a slice
//! of [`TradeRecord`] values and annotates every point with the running
//! peak and the fractional drawdown from that peak, so downstream metrics
//! (drawdown, returns, plotting) can consume a plain, ordered series.
//!
//! The module is market-agnostic: trades are just timestamps, a realized
//! PnL, and fees, in whatever currency units the caller uses. It performs
//! no network access, holds no credentials, and makes no claim about
//! future performance or profitability; it only accounts for trades that
//! have already closed in a backtest.
//!
//! Invalid input (non-finite numbers, negative fees, a non-positive
//! starting balance, out-of-order trades when sorting is disabled) is
//! reported through [`EquityCurveError`] instead of panicking. Empty
//! trade lists yield a curve containing only the initial point.

/// One closed trade contributing to the equity curve.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TradeRecord {
    /// When the trade closed, in milliseconds since the Unix epoch.
    /// Any monotonic clock works; only ordering is used.
    pub closed_at_ms: i64,
    /// Realized profit or loss before fees, in account currency units.
    /// Positive for a winning trade, negative for a losing one.
    pub realized_pnl: f64,
    /// Total fees and commissions charged for the trade. Must be
    /// greater than or equal to zero; it is subtracted from
    /// `realized_pnl`.
    pub fees: f64,
}

impl TradeRecord {
    /// Creates a trade record from its closing time, gross PnL, and fees.
    pub fn new(closed_at_ms: i64, realized_pnl: f64, fees: f64) -> Self {
        Self {
            closed_at_ms,
            realized_pnl,
            fees,
        }
    }

    /// Net profit or loss after fees: `realized_pnl - fees`.
    pub fn net_pnl(&self) -> f64 {
        self.realized_pnl - self.fees
    }

    /// True when the trade made money after fees.
    pub fn is_win(&self) -> bool {
        self.net_pnl() > 0.0
    }

    /// True when the trade lost money after fees.
    pub fn is_loss(&self) -> bool {
        self.net_pnl() < 0.0
    }
}

/// One point on the equity curve.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EquityPoint {
    /// Position in the curve, starting at zero for the initial point.
    pub sequence: usize,
    /// Closing time of the trade that produced this point, or `None`
    /// for the initial point before any trade.
    pub timestamp_ms: Option<i64>,
    /// Index of the trade in the caller's original slice, or `None`
    /// for the initial point. Preserved when trades are re-sorted.
    pub trade_index: Option<usize>,
    /// Account equity after this trade (or the initial equity).
    pub equity: f64,
    /// Net PnL of the trade that produced this point; zero initially.
    pub net_pnl: f64,
    /// Sum of net PnL over all trades applied so far.
    pub cumulative_net_pnl: f64,
    /// Sum of fees over all trades applied so far.
    pub cumulative_fees: f64,
    /// Highest equity seen up to and including this point.
    pub running_peak: f64,
    /// Fractional decline from `running_peak`, in `[0.0, 1.0]` for
    /// non-negative equity. Zero at a new peak. It exceeds `1.0` only
    /// if equity goes negative.
    pub drawdown_fraction: f64,
}

impl EquityPoint {
    /// True for the starting point before any trade was applied.
    pub fn is_initial(&self) -> bool {
        self.trade_index.is_none()
    }

    /// Drawdown from the running peak as a percentage (e.g. `25.0`).
    pub fn drawdown_percent(&self) -> f64 {
        self.drawdown_fraction * 100.0
    }
}

/// Why an equity curve could not be built.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EquityCurveError {
    /// Initial equity was not finite or not greater than zero.
    InvalidInitialEquity,
    /// A trade had a non-finite PnL or fee. `index` is its position
    /// in the caller's original slice.
    NonFiniteTrade {
        /// Index of the offending trade in the input slice.
        index: usize,
    },
    /// A trade had negative fees. `index` is its position in the
    /// caller's original slice.
    NegativeFees {
        /// Index of the offending trade in the input slice.
        index: usize,
    },
    /// Trades were not in non-decreasing closing-time order and
    /// sorting was disabled. `index` is the first out-of-order trade
    /// in the caller's original slice.
    OutOfOrder {
        /// Index of the first out-of-order trade in the input slice.
        index: usize,
    },
    /// Applying a trade overflowed equity to a non-finite value.
    /// `index` is that trade's position in the caller's slice.
    EquityOverflow {
        /// Index of the trade that overflowed equity.
        index: usize,
    },
}

impl EquityCurveError {
    /// Short human-readable description of the failure.
    pub fn message(&self) -> &'static str {
        match self {
            EquityCurveError::InvalidInitialEquity => {
                "initial equity must be finite and greater than zero"
            }
            EquityCurveError::NonFiniteTrade { .. } => "trade PnL and fees must be finite",
            EquityCurveError::NegativeFees { .. } => "trade fees must not be negative",
            EquityCurveError::OutOfOrder { .. } => "trades must be ordered by closing time",
            EquityCurveError::EquityOverflow { .. } => "equity overflowed to a non-finite value",
        }
    }
}

/// Aggregate statistics over a built equity curve.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EquityCurveSummary {
    /// Equity before any trade.
    pub initial_equity: f64,
    /// Equity after the last applied trade.
    pub final_equity: f64,
    /// Highest equity reached, including the initial point.
    pub peak_equity: f64,
    /// Lowest equity reached, including the initial point.
    pub trough_equity: f64,
    /// Sum of net PnL over applied trades.
    pub total_net_pnl: f64,
    /// Sum of fees over applied trades.
    pub total_fees: f64,
    /// `total_net_pnl / initial_equity` as a fraction (0.10 = +10%).
    pub total_return_fraction: f64,
    /// Largest fractional decline from a running peak, as a fraction.
    pub max_drawdown_fraction: f64,
    /// Applied trades with positive net PnL.
    pub winning_trades: usize,
    /// Applied trades with negative net PnL.
    pub losing_trades: usize,
    /// Applied trades with exactly zero net PnL.
    pub breakeven_trades: usize,
    /// Trades actually applied to the curve.
    pub trades_applied: usize,
    /// Trades not applied because the account was ruined first.
    pub trades_skipped: usize,
    /// True when equity reached zero or below and building stopped.
    pub ruined: bool,
}

impl EquityCurveSummary {
    /// Total return as a percentage (e.g. `10.0` for +10%).
    pub fn total_return_percent(&self) -> f64 {
        self.total_return_fraction * 100.0
    }

    /// Maximum drawdown as a percentage of the preceding peak.
    pub fn max_drawdown_percent(&self) -> f64 {
        self.max_drawdown_fraction * 100.0
    }

    /// Fraction of applied trades that won, or `0.0` with no trades.
    pub fn win_rate(&self) -> f64 {
        if self.trades_applied == 0 {
            return 0.0;
        }
        self.winning_trades as f64 / self.trades_applied as f64
    }
}

/// A built equity curve: ordered points plus build metadata.
#[derive(Debug, Clone, PartialEq)]
pub struct EquityCurve {
    /// Equity before any trade was applied.
    pub initial_equity: f64,
    /// Curve points, oldest first. The first point is the initial
    /// equity unless the builder was told to omit it; an empty trade
    /// list still yields that single point by default.
    pub points: Vec<EquityPoint>,
    /// Trades not applied because the account was ruined first.
    pub trades_skipped: usize,
    /// True when equity reached zero or below during the build.
    pub ruined: bool,
}

impl EquityCurve {
    /// Equity after the last applied trade, or the initial equity
    /// when no point is present.
    pub fn final_equity(&self) -> f64 {
        match self.points.last() {
            Some(point) => point.equity,
            None => self.initial_equity,
        }
    }

    /// Number of trades applied (points excluding the initial point).
    pub fn trades_applied(&self) -> usize {
        self.points
            .iter()
            .filter(|point| !point.is_initial())
            .count()
    }

    /// True when no trade was applied.
    pub fn is_empty(&self) -> bool {
        self.trades_applied() == 0
    }

    /// Plain equity values, oldest first, for metrics that take a
    /// bare series (drawdown, Sharpe, plotting).
    pub fn values(&self) -> Vec<f64> {
        self.points.iter().map(|point| point.equity).collect()
    }

    /// Timestamps of trade points, oldest first. The initial point,
    /// which has no timestamp, is excluded.
    pub fn timestamps_ms(&self) -> Vec<i64> {
        self.points
            .iter()
            .filter_map(|point| point.timestamp_ms)
            .collect()
    }

    /// Highest equity reached, including the initial point.
    pub fn peak_equity(&self) -> f64 {
        let mut peak = self.initial_equity;
        for point in &self.points {
            if point.equity > peak {
                peak = point.equity;
            }
        }
        peak
    }

    /// Lowest equity reached, including the initial point.
    pub fn trough_equity(&self) -> f64 {
        let mut trough = self.initial_equity;
        for point in &self.points {
            if point.equity < trough {
                trough = point.equity;
            }
        }
        trough
    }

    /// Largest fractional drawdown observed at any point.
    pub fn max_drawdown_fraction(&self) -> f64 {
        let mut worst = 0.0_f64;
        for point in &self.points {
            if point.drawdown_fraction > worst {
                worst = point.drawdown_fraction;
            }
        }
        worst
    }

    /// Aggregate statistics for this curve.
    pub fn summary(&self) -> EquityCurveSummary {
        let mut winning = 0_usize;
        let mut losing = 0_usize;
        let mut breakeven = 0_usize;
        let mut total_fees = 0.0_f64;
        for point in &self.points {
            if point.is_initial() {
                continue;
            }
            total_fees = point.cumulative_fees;
            if point.net_pnl > 0.0 {
                winning = winning.saturating_add(1);
            } else if point.net_pnl < 0.0 {
                losing = losing.saturating_add(1);
            } else {
                breakeven = breakeven.saturating_add(1);
            }
        }
        let final_equity = self.final_equity();
        let total_net_pnl = final_equity - self.initial_equity;
        EquityCurveSummary {
            initial_equity: self.initial_equity,
            final_equity,
            peak_equity: self.peak_equity(),
            trough_equity: self.trough_equity(),
            total_net_pnl,
            total_fees,
            total_return_fraction: total_net_pnl / self.initial_equity,
            max_drawdown_fraction: self.max_drawdown_fraction(),
            winning_trades: winning,
            losing_trades: losing,
            breakeven_trades: breakeven,
            trades_applied: self.trades_applied(),
            trades_skipped: self.trades_skipped,
            ruined: self.ruined,
        }
    }
}

/// Configurable equity curve builder.
///
/// Defaults: trades are stably sorted by closing time, the initial
/// point is included, and building stops (marking the curve ruined)
/// once equity reaches zero or below, since a ruined account cannot
/// keep trading. Each behaviour can be switched off.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EquityCurveBuilder {
    /// Equity before any trade. Must be finite and greater than zero.
    pub initial_equity: f64,
    /// Stably sort trades by `closed_at_ms` before applying them.
    /// When false, out-of-order input is an error.
    pub sort_by_time: bool,
    /// Include the starting point (before any trade) in the curve.
    pub include_initial_point: bool,
    /// Stop applying trades once equity reaches zero or below.
    pub stop_at_ruin: bool,
}

impl EquityCurveBuilder {
    /// Builder with default options for the given initial equity.
    pub fn new(initial_equity: f64) -> Self {
        Self {
            initial_equity,
            sort_by_time: true,
            include_initial_point: true,
            stop_at_ruin: true,
        }
    }

    /// Sets whether trades are sorted by closing time.
    pub fn with_sort_by_time(mut self, sort_by_time: bool) -> Self {
        self.sort_by_time = sort_by_time;
        self
    }

    /// Sets whether the initial point is included in the curve.
    pub fn with_initial_point(mut self, include_initial_point: bool) -> Self {
        self.include_initial_point = include_initial_point;
        self
    }

    /// Sets whether building stops when equity reaches zero or below.
    pub fn with_stop_at_ruin(mut self, stop_at_ruin: bool) -> Self {
        self.stop_at_ruin = stop_at_ruin;
        self
    }

    /// Builds the equity curve from closed trades.
    ///
    /// Trades with equal closing times keep their input order. On
    /// ruin with `stop_at_ruin` enabled, the trade that ruined the
    /// account is included and the remaining trades are counted in
    /// `trades_skipped` rather than applied.
    pub fn build(&self, trades: &[TradeRecord]) -> Result<EquityCurve, EquityCurveError> {
        if !self.initial_equity.is_finite() || self.initial_equity <= 0.0 {
            return Err(EquityCurveError::InvalidInitialEquity);
        }
        for (index, trade) in trades.iter().enumerate() {
            if !trade.realized_pnl.is_finite() || !trade.fees.is_finite() {
                return Err(EquityCurveError::NonFiniteTrade { index });
            }
            if trade.fees < 0.0 {
                return Err(EquityCurveError::NegativeFees { index });
            }
        }

        let mut order: Vec<usize> = (0..trades.len()).collect();
        if self.sort_by_time {
            // Stable sort: equal timestamps keep input order.
            order.sort_by_key(|&index| trades[index].closed_at_ms);
        } else {
            for pair in order.windows(2) {
                let previous = trades[pair[0]].closed_at_ms;
                let current = trades[pair[1]].closed_at_ms;
                if current < previous {
                    return Err(EquityCurveError::OutOfOrder { index: pair[1] });
                }
            }
        }

        let capacity = trades.len().saturating_add(1);
        let mut points: Vec<EquityPoint> = Vec::with_capacity(capacity);
        if self.include_initial_point {
            points.push(EquityPoint {
                sequence: 0,
                timestamp_ms: None,
                trade_index: None,
                equity: self.initial_equity,
                net_pnl: 0.0,
                cumulative_net_pnl: 0.0,
                cumulative_fees: 0.0,
                running_peak: self.initial_equity,
                drawdown_fraction: 0.0,
            });
        }

        let mut equity = self.initial_equity;
        let mut running_peak = self.initial_equity;
        let mut cumulative_net_pnl = 0.0_f64;
        let mut cumulative_fees = 0.0_f64;
        let mut ruined = false;
        let mut trades_skipped = 0_usize;

        for (position, &index) in order.iter().enumerate() {
            if ruined && self.stop_at_ruin {
                trades_skipped = order.len().saturating_sub(position);
                break;
            }
            let trade = trades[index];
            let net_pnl = trade.net_pnl();
            let next_equity = equity + net_pnl;
            if !next_equity.is_finite() {
                return Err(EquityCurveError::EquityOverflow { index });
            }
            equity = next_equity;
            cumulative_net_pnl += net_pnl;
            cumulative_fees += trade.fees;
            if equity > running_peak {
                running_peak = equity;
            }
            let drawdown_fraction = if running_peak > 0.0 && equity < running_peak {
                (running_peak - equity) / running_peak
            } else {
                0.0
            };
            let sequence = points.len();
            points.push(EquityPoint {
                sequence,
                timestamp_ms: Some(trade.closed_at_ms),
                trade_index: Some(index),
                equity,
                net_pnl,
                cumulative_net_pnl,
                cumulative_fees,
                running_peak,
                drawdown_fraction,
            });
            if equity <= 0.0 {
                ruined = true;
            }
        }

        Ok(EquityCurve {
            initial_equity: self.initial_equity,
            points,
            trades_skipped,
            ruined,
        })
    }

    /// Builds a curve from bare net PnL values (fees already included),
    /// stamping trades with synthetic timestamps `0, 1, 2, ...` in
    /// input order. Useful when only per-trade results are known.
    pub fn build_from_net_pnls(&self, net_pnls: &[f64]) -> Result<EquityCurve, EquityCurveError> {
        let mut trades: Vec<TradeRecord> = Vec::with_capacity(net_pnls.len());
        for (index, &net_pnl) in net_pnls.iter().enumerate() {
            let timestamp_ms = i64::try_from(index).unwrap_or(i64::MAX);
            trades.push(TradeRecord::new(timestamp_ms, net_pnl, 0.0));
        }
        // Synthetic timestamps are already ordered; never re-sort so
        // equal (clamped) stamps cannot reorder the input.
        let mut builder = *self;
        builder.sort_by_time = false;
        builder.build(&trades)
    }
}

/// Convenience wrapper: default builder over `trades`.
pub fn build_equity_curve(
    initial_equity: f64,
    trades: &[TradeRecord],
) -> Result<EquityCurve, EquityCurveError> {
    EquityCurveBuilder::new(initial_equity).build(trades)
}

/// Convenience wrapper: default builder over bare net PnL values.
pub fn equity_curve_from_net_pnls(
    initial_equity: f64,
    net_pnls: &[f64],
) -> Result<EquityCurve, EquityCurveError> {
    EquityCurveBuilder::new(initial_equity).build_from_net_pnls(net_pnls)
}

/// Just the equity values from bare net PnLs, or an empty vector when
/// the inputs are invalid. Includes the initial equity first.
pub fn equity_values_from_net_pnls(initial_equity: f64, net_pnls: &[f64]) -> Vec<f64> {
    match equity_curve_from_net_pnls(initial_equity, net_pnls) {
        Ok(curve) => curve.values(),
        Err(_) => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EPSILON: f64 = 1e-9;

    fn assert_close(actual: f64, expected: f64) {
        assert!(
            (actual - expected).abs() < EPSILON,
            "expected {expected}, got {actual}"
        );
    }

    fn assert_values_close(actual: &[f64], expected: &[f64]) {
        assert_eq!(actual.len(), expected.len());
        for (actual_value, expected_value) in actual.iter().zip(expected.iter()) {
            assert_close(*actual_value, *expected_value);
        }
    }

    #[test]
    fn builds_curve_with_fees_peak_and_drawdown() {
        let trades = [
            TradeRecord::new(1_000, 120.0, 20.0),
            TradeRecord::new(2_000, -275.0, 0.0),
            TradeRecord::new(3_000, 50.0, 25.0),
        ];
        let curve = build_equity_curve(1_000.0, &trades).expect("valid trades");
        assert_eq!(curve.points.len(), 4);
        assert!(curve.points[0].is_initial());
        assert_close(curve.points[1].equity, 1_100.0);
        assert_close(curve.points[2].equity, 825.0);
        assert_close(curve.points[2].running_peak, 1_100.0);
        assert_close(curve.points[2].drawdown_fraction, 0.25);
        assert_close(curve.points[2].drawdown_percent(), 25.0);
        assert_close(curve.final_equity(), 850.0);
        assert_eq!(curve.timestamps_ms(), vec![1_000, 2_000, 3_000]);
        assert!(!curve.ruined);
        assert_eq!(curve.trades_applied(), 3);

        let summary = curve.summary();
        assert_close(summary.total_net_pnl, -150.0);
        assert_close(summary.total_fees, 45.0);
        assert_close(summary.total_return_fraction, -0.15);
        assert_close(summary.total_return_percent(), -15.0);
        assert_close(summary.max_drawdown_fraction, 0.25);
        assert_close(summary.peak_equity, 1_100.0);
        assert_close(summary.trough_equity, 825.0);
        assert_eq!(summary.winning_trades, 2);
        assert_eq!(summary.losing_trades, 1);
        assert_eq!(summary.breakeven_trades, 0);
        assert_close(summary.win_rate(), 2.0 / 3.0);
    }

    #[test]
    fn sorts_by_time_and_preserves_original_indices() {
        let trades = [
            TradeRecord::new(3_000, 30.0, 0.0),
            TradeRecord::new(1_000, 10.0, 0.0),
            TradeRecord::new(2_000, -5.0, 0.0),
        ];
        let curve = build_equity_curve(100.0, &trades).expect("valid trades");
        assert_values_close(&curve.values(), &[100.0, 110.0, 105.0, 135.0]);
        let indices: Vec<Option<usize>> =
            curve.points.iter().map(|point| point.trade_index).collect();
        assert_eq!(indices, vec![None, Some(1), Some(2), Some(0)]);

        // With sorting disabled the same input is rejected, not reordered.
        let strict = EquityCurveBuilder::new(100.0).with_sort_by_time(false);
        assert_eq!(
            strict.build(&trades),
            Err(EquityCurveError::OutOfOrder { index: 1 })
        );
    }

    #[test]
    fn empty_and_invalid_inputs_never_panic() {
        let curve = build_equity_curve(500.0, &[]).expect("empty is valid");
        assert_eq!(curve.points.len(), 1);
        assert!(curve.is_empty());
        assert_close(curve.final_equity(), 500.0);
        let summary = curve.summary();
        assert_close(summary.total_return_fraction, 0.0);
        assert_close(summary.win_rate(), 0.0);
        assert_eq!(summary.trades_applied, 0);

        assert_eq!(
            build_equity_curve(0.0, &[]),
            Err(EquityCurveError::InvalidInitialEquity)
        );
        assert_eq!(
            build_equity_curve(f64::NAN, &[]),
            Err(EquityCurveError::InvalidInitialEquity)
        );
        let bad_pnl = [TradeRecord::new(1, f64::INFINITY, 0.0)];
        assert_eq!(
            build_equity_curve(100.0, &bad_pnl),
            Err(EquityCurveError::NonFiniteTrade { index: 0 })
        );
        let bad_fees = [TradeRecord::new(1, 10.0, -1.0)];
        assert_eq!(
            build_equity_curve(100.0, &bad_fees),
            Err(EquityCurveError::NegativeFees { index: 0 })
        );
        assert!(equity_values_from_net_pnls(-1.0, &[10.0]).is_empty());
    }

    #[test]
    fn ruin_stops_building_and_counts_skipped_trades() {
        let trades = [
            TradeRecord::new(1, -60.0, 0.0),
            TradeRecord::new(2, -50.0, 0.0),
            TradeRecord::new(3, 1_000.0, 0.0),
        ];
        let curve = build_equity_curve(100.0, &trades).expect("valid trades");
        assert!(curve.ruined);
        assert_eq!(curve.trades_applied(), 2);
        assert_eq!(curve.trades_skipped, 1);
        assert_close(curve.final_equity(), -10.0);
        // Drawdown past zero exceeds 100% of the initial peak.
        assert_close(curve.max_drawdown_fraction(), 1.1);

        // Opting out of the ruin stop applies every trade.
        let builder = EquityCurveBuilder::new(100.0).with_stop_at_ruin(false);
        let full = builder.build(&trades).expect("valid trades");
        assert_eq!(full.trades_applied(), 3);
        assert_eq!(full.trades_skipped, 0);
        assert_close(full.final_equity(), 990.0);
    }

    #[test]
    fn net_pnl_convenience_and_initial_point_option() {
        let curve = equity_curve_from_net_pnls(200.0, &[50.0, -25.0, 0.0]).expect("valid pnls");
        assert_values_close(&curve.values(), &[200.0, 250.0, 225.0, 225.0]);
        assert_eq!(curve.timestamps_ms(), vec![0, 1, 2]);
        let summary = curve.summary();
        assert_eq!(summary.breakeven_trades, 1);
        assert_close(summary.total_fees, 0.0);

        let builder = EquityCurveBuilder::new(200.0).with_initial_point(false);
        let bare = builder.build_from_net_pnls(&[50.0]).expect("valid pnls");
        assert_values_close(&bare.values(), &[250.0]);
        assert_eq!(bare.points[0].sequence, 0);
        assert_close(bare.summary().initial_equity, 200.0);

        assert_values_close(
            &equity_values_from_net_pnls(100.0, &[10.0, -5.0]),
            &[100.0, 110.0, 105.0],
        );
    }
}
