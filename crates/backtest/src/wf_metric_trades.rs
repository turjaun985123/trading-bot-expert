//! Trade-count and holding-period metrics for walk-forward folds.
//!
//! A trade is described only by its entry/exit bar indices inside one
//! out-of-sample test fold. This module counts trades and measures how
//! long they were held; fills (closed-bar signal, next-open fill),
//! fee/slippage accounting, and force-closing positions at fold
//! boundaries are the caller's responsibility, so holding periods
//! never leak across folds. The **pooled** average holding period
//! weights every trade equally, while the **mean fold** average
//! weights every fold that traded equally. Trade count is a
//! cost/overfitting diagnostic, not a quality signal: at 10 bps fee +
//! 5 bps slippage per side more trades mean more drag, and few-trade
//! folds give noisy estimates. No future-performance claim.

/// One closed long-only trade inside a walk-forward test fold.
/// `exit_bar` is the bar whose open filled the exit, so entry at bar
/// `10` and exit at bar `25` is a holding period of `15` bars.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TradeSpan {
    /// Index of the walk-forward fold the trade belongs to.
    pub fold_index: usize,
    /// Bar index of the entry fill.
    pub entry_bar: usize,
    /// Bar index of the exit fill; must be at or after `entry_bar`.
    pub exit_bar: usize,
}

impl TradeSpan {
    /// Creates a trade span for `fold_index` from entry to exit bar.
    pub fn new(fold_index: usize, entry_bar: usize, exit_bar: usize) -> Self {
        Self {
            fold_index,
            entry_bar,
            exit_bar,
        }
    }

    /// Holding period in bars, `exit_bar - entry_bar`; `None` when
    /// invalid (exit before entry, a caller bug). Same-bar is `Some(0)`.
    pub fn holding_bars(&self) -> Option<usize> {
        self.exit_bar.checked_sub(self.entry_bar)
    }

    /// Returns `true` when the exit is not before the entry.
    pub fn is_valid(&self) -> bool {
        self.holding_bars().is_some()
    }
}

/// Trade-count and holding-period summary for one fold.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct FoldTradeStats {
    /// Index of the fold these statistics describe.
    pub fold_index: usize,
    /// Valid closed trades counted in this fold.
    pub trades: usize,
    /// Invalid spans skipped (exit before entry); never counted above.
    pub invalid_spans: usize,
    /// Sum of holding periods over counted trades, in bars.
    pub total_holding_bars: usize,
    /// Mean holding period in bars; `None` (not `0.0`) when no trades.
    pub avg_holding_bars: Option<f64>,
    /// Median holding period in bars; `None` when no trades.
    pub median_holding_bars: Option<f64>,
    /// Shortest holding period in bars; `None` when no trades.
    pub min_holding_bars: Option<usize>,
    /// Longest holding period in bars; `None` when no trades.
    pub max_holding_bars: Option<usize>,
}

impl FoldTradeStats {
    /// Returns `true` when the fold contained no valid trades.
    pub fn is_empty(&self) -> bool {
        self.trades == 0
    }

    /// Trades per 100 test bars (672 bars = 7-day 15m fold); `None`
    /// when `test_bars` is zero.
    pub fn trades_per_100_bars(&self, test_bars: usize) -> Option<f64> {
        if test_bars == 0 {
            None
        } else {
            Some(self.trades as f64 * 100.0 / test_bars as f64)
        }
    }
}

/// Trade-count and holding-period summary across all folds.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct TradeCountSummary {
    /// Folds in the walk-forward plan, including empty ones.
    pub folds: usize,
    /// Valid closed trades counted across all folds.
    pub total_trades: usize,
    /// Spans skipped as invalid or belonging to no fold in the plan.
    pub invalid_spans: usize,
    /// Folds that contained no valid trades.
    pub empty_folds: usize,
    /// Mean trades per fold, empty folds included; `None` if no folds.
    pub mean_trades_per_fold: Option<f64>,
    /// Fewest trades in any fold; `None` when there are no folds.
    pub min_trades_per_fold: Option<usize>,
    /// Most trades in any fold; `None` when there are no folds.
    pub max_trades_per_fold: Option<usize>,
    /// Pooled mean holding period, weighting every trade equally.
    /// `None` when there are no valid trades.
    pub avg_holding_bars: Option<f64>,
    /// Mean of per-fold average holding periods, weighting every fold
    /// that traded equally. `None` when no fold traded.
    pub mean_fold_avg_holding_bars: Option<f64>,
}

/// Mean holding period in bars over valid spans; invalid spans are
/// skipped and `None` is returned when no valid span remains.
pub fn avg_holding_bars(spans: &[TradeSpan]) -> Option<f64> {
    let mut total: usize = 0;
    let mut count: usize = 0;
    for span in spans {
        if let Some(holding) = span.holding_bars() {
            total += holding;
            count += 1;
        }
    }
    if count == 0 {
        None
    } else {
        Some(total as f64 / count as f64)
    }
}

/// Summarizes one fold. Spans of other folds are ignored entirely;
/// invalid spans of this fold are counted in `invalid_spans`.
pub fn summarize_fold(fold_index: usize, spans: &[TradeSpan]) -> FoldTradeStats {
    let mut holdings: Vec<usize> = Vec::new();
    let mut invalid_spans: usize = 0;
    for span in spans.iter().filter(|span| span.fold_index == fold_index) {
        match span.holding_bars() {
            Some(holding) => holdings.push(holding),
            None => invalid_spans += 1,
        }
    }
    holdings.sort_unstable();
    let trades = holdings.len();
    let total_holding_bars: usize = holdings.iter().sum();
    FoldTradeStats {
        fold_index,
        trades,
        invalid_spans,
        total_holding_bars,
        avg_holding_bars: if trades == 0 {
            None
        } else {
            Some(total_holding_bars as f64 / trades as f64)
        },
        median_holding_bars: median_sorted(&holdings),
        min_holding_bars: holdings.first().copied(),
        max_holding_bars: holdings.last().copied(),
    }
}

/// Valid trade count of each fold, in fold order. Exactly `fold_count`
/// entries are returned, so empty folds appear as `0`. Invalid spans
/// and spans outside the plan are not counted.
pub fn trades_per_fold(fold_count: usize, spans: &[TradeSpan]) -> Vec<usize> {
    let mut counts = vec![0_usize; fold_count];
    for span in spans {
        if span.is_valid() {
            if let Some(count) = counts.get_mut(span.fold_index) {
                *count += 1;
            }
        }
    }
    counts
}

/// Summarizes a whole plan of `fold_count` folds (e.g. 8 for 30d
/// train / 7d test / 7d step). Out-of-range and invalid spans are
/// tallied in `invalid_spans` and excluded from every other figure.
pub fn summarize_folds(fold_count: usize, spans: &[TradeSpan]) -> TradeCountSummary {
    let per_fold: Vec<FoldTradeStats> = (0..fold_count)
        .map(|fold_index| summarize_fold(fold_index, spans))
        .collect();
    let out_of_plan = spans
        .iter()
        .filter(|span| span.fold_index >= fold_count)
        .count();
    let invalid_spans = out_of_plan + per_fold.iter().map(|f| f.invalid_spans).sum::<usize>();
    let total_trades: usize = per_fold.iter().map(|f| f.trades).sum();
    let total_holding: usize = per_fold.iter().map(|f| f.total_holding_bars).sum();
    let fold_avgs: Vec<f64> = per_fold.iter().filter_map(|f| f.avg_holding_bars).collect();
    TradeCountSummary {
        folds: fold_count,
        total_trades,
        invalid_spans,
        empty_folds: per_fold.iter().filter(|f| f.is_empty()).count(),
        mean_trades_per_fold: if fold_count == 0 {
            None
        } else {
            Some(total_trades as f64 / fold_count as f64)
        },
        min_trades_per_fold: per_fold.iter().map(|f| f.trades).min(),
        max_trades_per_fold: per_fold.iter().map(|f| f.trades).max(),
        avg_holding_bars: if total_trades == 0 {
            None
        } else {
            Some(total_holding as f64 / total_trades as f64)
        },
        mean_fold_avg_holding_bars: if fold_avgs.is_empty() {
            None
        } else {
            Some(fold_avgs.iter().sum::<f64>() / fold_avgs.len() as f64)
        },
    }
}

/// Median of an ascending-sorted slice, if non-empty.
fn median_sorted(sorted: &[usize]) -> Option<f64> {
    let len = sorted.len();
    if len == 0 {
        None
    } else if len % 2 == 1 {
        sorted.get(len / 2).map(|value| *value as f64)
    } else {
        match (sorted.get(len / 2 - 1), sorted.get(len / 2)) {
            (Some(low), Some(high)) => Some((*low as f64 + *high as f64) / 2.0),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn span(fold: usize, entry: usize, exit: usize) -> TradeSpan {
        TradeSpan::new(fold, entry, exit)
    }

    fn assert_close(actual: Option<f64>, expected: f64) {
        let value = actual.expect("expected a value");
        assert!(
            (value - expected).abs() < 1e-9,
            "expected {expected}, got {value}"
        );
    }

    #[test]
    fn holding_bars_is_exit_minus_entry() {
        assert_eq!(span(0, 10, 25).holding_bars(), Some(15));
        assert_eq!(span(0, 10, 10).holding_bars(), Some(0));
        assert!(span(0, 10, 10).is_valid());
    }

    #[test]
    fn exit_before_entry_is_invalid_not_zero() {
        let bad = span(0, 25, 10);
        assert_eq!(bad.holding_bars(), None);
        assert!(!bad.is_valid());
        assert_eq!(avg_holding_bars(&[bad]), None);
        assert_eq!(avg_holding_bars(&[]), None);
    }

    #[test]
    fn avg_holding_bars_skips_invalid_spans() {
        let spans = [span(0, 0, 10), span(0, 20, 50), span(0, 90, 10)];
        assert_close(avg_holding_bars(&spans), 20.0);
    }

    #[test]
    fn summarize_fold_counts_only_its_own_fold() {
        let spans = [
            span(0, 0, 10),
            span(0, 20, 60),
            span(0, 70, 60),
            span(1, 0, 5),
        ];
        let fold = summarize_fold(0, &spans);
        assert_eq!(fold.trades, 2);
        assert_eq!(fold.invalid_spans, 1);
        assert_eq!(fold.total_holding_bars, 50);
        assert_close(fold.avg_holding_bars, 25.0);
        assert_close(fold.median_holding_bars, 25.0);
        assert_eq!(fold.min_holding_bars, Some(10));
        assert_eq!(fold.max_holding_bars, Some(40));
        assert!(!fold.is_empty());
    }

    #[test]
    fn empty_fold_reports_none_not_zero() {
        let fold = summarize_fold(3, &[span(0, 0, 10)]);
        assert_eq!(fold.trades, 0);
        assert!(fold.is_empty());
        assert_eq!(fold.avg_holding_bars, None);
        assert_eq!(fold.median_holding_bars, None);
        assert_eq!(fold.min_holding_bars, None);
    }

    #[test]
    fn median_uses_middle_value_for_odd_counts() {
        let spans = [span(0, 0, 30), span(0, 0, 10), span(0, 0, 20)];
        let fold = summarize_fold(0, &spans);
        assert_close(fold.median_holding_bars, 20.0);
        assert_close(fold.avg_holding_bars, 20.0);
    }

    #[test]
    fn trades_per_fold_keeps_empty_folds_as_zero() {
        let spans = [
            span(0, 0, 10),
            span(0, 20, 30),
            span(2, 0, 5),
            span(2, 9, 1),
        ];
        assert_eq!(trades_per_fold(4, &spans), vec![2, 0, 1, 0]);
        assert_eq!(trades_per_fold(0, &spans), Vec::<usize>::new());
    }

    #[test]
    fn summarize_folds_pools_trades_and_averages_folds() {
        // Fold 0: three 10-bar trades; fold 1 empty; fold 2: one 40-bar
        // trade. Pooled avg = 70/4 = 17.5; mean fold avg = (10+40)/2.
        let spans = [
            span(0, 0, 10),
            span(0, 20, 30),
            span(0, 40, 50),
            span(2, 0, 40),
        ];
        let summary = summarize_folds(3, &spans);
        assert_eq!(summary.folds, 3);
        assert_eq!(summary.total_trades, 4);
        assert_eq!(summary.invalid_spans, 0);
        assert_eq!(summary.empty_folds, 1);
        assert_close(summary.mean_trades_per_fold, 4.0 / 3.0);
        assert_eq!(summary.min_trades_per_fold, Some(0));
        assert_eq!(summary.max_trades_per_fold, Some(3));
        assert_close(summary.avg_holding_bars, 17.5);
        assert_close(summary.mean_fold_avg_holding_bars, 25.0);
    }

    #[test]
    fn summarize_folds_tallies_invalid_and_out_of_plan() {
        let spans = [span(0, 0, 10), span(0, 30, 20), span(9, 0, 10)];
        let summary = summarize_folds(2, &spans);
        assert_eq!(summary.total_trades, 1);
        assert_eq!(summary.invalid_spans, 2);
        assert_eq!(summary.empty_folds, 1);
        assert_close(summary.avg_holding_bars, 10.0);
    }

    #[test]
    fn summarize_folds_with_no_folds_or_trades() {
        let summary = summarize_folds(0, &[]);
        assert_eq!(summary.mean_trades_per_fold, None);
        assert_eq!(summary.min_trades_per_fold, None);
        assert_eq!(summary.avg_holding_bars, None);
        assert_eq!(summary.mean_fold_avg_holding_bars, None);
        let quiet = summarize_folds(8, &[]);
        assert_eq!(quiet.empty_folds, 8);
        assert_close(quiet.mean_trades_per_fold, 0.0);
        assert_eq!(quiet.avg_holding_bars, None);
    }

    #[test]
    fn trades_per_100_bars_scales_by_test_window() {
        // 7-day fold of 15-minute bars = 672 bars.
        let spans: Vec<TradeSpan> = (0..7).map(|i| span(0, i * 90, i * 90 + 10)).collect();
        let fold = summarize_fold(0, &spans);
        assert_close(fold.trades_per_100_bars(672), 700.0 / 672.0);
        assert_eq!(fold.trades_per_100_bars(0), None);
    }
}
