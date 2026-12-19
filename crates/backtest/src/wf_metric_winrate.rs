//! Win rate from closed-trade returns, per walk-forward fold and pooled.
//!
//! A trade return here is the net fractional return of one closed long-only
//! trade (for example `0.012` for +1.2%), already net of the fees and
//! slippage charged on both sides. This module only classifies and counts
//! those returns; it does not simulate fills, so the no-look-ahead rule
//! (closed-bar signal, next-open fill) is the caller's responsibility.
//!
//! Two aggregations are kept distinct on purpose:
//!
//! * the **pooled** win rate counts every out-of-sample trade once, so
//!   folds with more trades weigh more; and
//! * the **mean fold** win rate averages per-fold rates, so each test fold
//!   weighs equally regardless of how many trades it contained.
//!
//! Reporting both avoids hiding a result that rests on one busy fold.
//! Win rate alone says nothing about profitability: it must be read with
//! average win/loss sizes (also provided) and total return. Nothing here
//! is a claim about future performance.

/// Win-rate summary over a set of closed-trade returns.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct WinRateSummary {
    /// Finite trade returns classified (wins + losses + flats).
    pub trades: usize,
    /// Trades with return above the flat tolerance.
    pub wins: usize,
    /// Trades with return below the negative flat tolerance.
    pub losses: usize,
    /// Trades within the flat tolerance of zero.
    pub flats: usize,
    /// Non-finite returns skipped (NaN or infinite); never counted above.
    pub ignored_non_finite: usize,
    /// Wins divided by all classified trades, in `[0.0, 1.0]`.
    ///
    /// `None` when there are no classified trades, rather than a
    /// misleading `0.0` for an empty fold.
    pub win_rate: Option<f64>,
    /// Wins divided by wins plus losses, ignoring flats.
    ///
    /// `None` when there are no decisive trades.
    pub decisive_win_rate: Option<f64>,
    /// Mean return of winning trades (`None` when there are no wins).
    pub avg_win_return: Option<f64>,
    /// Mean return of losing trades, negative (`None` when no losses).
    pub avg_loss_return: Option<f64>,
    /// Mean return over all classified trades (`None` when empty).
    pub expectancy_per_trade: Option<f64>,
}

impl WinRateSummary {
    /// Returns `true` when no finite trade return was classified.
    pub fn is_empty(&self) -> bool {
        self.trades == 0
    }

    /// Returns the payoff ratio: average win over average loss magnitude.
    ///
    /// `None` unless both a win and a loss exist. A ratio above `1.0`
    /// means the average win is larger than the average loss; it does not
    /// by itself imply a positive expectancy.
    pub fn payoff_ratio(&self) -> Option<f64> {
        match (self.avg_win_return, self.avg_loss_return) {
            (Some(win), Some(loss)) if loss < 0.0 => Some(win / loss.abs()),
            _ => None,
        }
    }

    /// Returns the win rate that would break even at these win/loss sizes.
    ///
    /// With average win `W` and average loss magnitude `L`, expectancy is
    /// zero at a decisive win rate of `L / (W + L)`. `None` unless both a
    /// win and a loss exist.
    pub fn breakeven_win_rate(&self) -> Option<f64> {
        match (self.avg_win_return, self.avg_loss_return) {
            (Some(win), Some(loss)) if win > 0.0 && loss < 0.0 => {
                Some(loss.abs() / (win + loss.abs()))
            }
            _ => None,
        }
    }
}

fn tolerance(epsilon: f64) -> f64 {
    if epsilon.is_finite() {
        epsilon.abs()
    } else {
        0.0
    }
}

/// Summarises win rate and return sizes from closed-trade `returns`.
///
/// Returns within `epsilon` of zero (inclusive) are flats, which lets a
/// caller treat trades that merely covered their costs as neither wins
/// nor losses. The sign of `epsilon` is ignored; a non-finite `epsilon`
/// is treated as `0.0`. Non-finite returns are skipped and counted in
/// [`WinRateSummary::ignored_non_finite`] instead of distorting the rate.
#[allow(clippy::cast_precision_loss)]
pub fn summarise_returns(returns: &[f64], epsilon: f64) -> WinRateSummary {
    let tol = tolerance(epsilon);
    let mut summary = WinRateSummary::default();
    let mut win_sum = 0.0_f64;
    let mut loss_sum = 0.0_f64;
    let mut total_sum = 0.0_f64;
    for &ret in returns {
        if !ret.is_finite() {
            summary.ignored_non_finite = summary.ignored_non_finite.saturating_add(1);
            continue;
        }
        summary.trades = summary.trades.saturating_add(1);
        total_sum += ret;
        if ret > tol {
            summary.wins = summary.wins.saturating_add(1);
            win_sum += ret;
        } else if ret < -tol {
            summary.losses = summary.losses.saturating_add(1);
            loss_sum += ret;
        } else {
            summary.flats = summary.flats.saturating_add(1);
        }
    }
    if summary.trades > 0 {
        summary.win_rate = Some(summary.wins as f64 / summary.trades as f64);
        summary.expectancy_per_trade = Some(total_sum / summary.trades as f64);
    }
    let decisive = summary.wins.saturating_add(summary.losses);
    if decisive > 0 {
        summary.decisive_win_rate = Some(summary.wins as f64 / decisive as f64);
    }
    if summary.wins > 0 {
        summary.avg_win_return = Some(win_sum / summary.wins as f64);
    }
    if summary.losses > 0 {
        summary.avg_loss_return = Some(loss_sum / summary.losses as f64);
    }
    summary
}

/// Returns just the win rate from `returns` (`None` when empty).
///
/// See [`summarise_returns`] for the meaning of `epsilon`.
pub fn win_rate_from_returns(returns: &[f64], epsilon: f64) -> Option<f64> {
    summarise_returns(returns, epsilon).win_rate
}

/// Summarises each walk-forward test fold separately, in fold order.
///
/// Empty folds yield an empty summary with `win_rate: None`; they are
/// kept in the output so fold indices stay aligned with the fold plan.
pub fn summarise_folds(folds: &[&[f64]], epsilon: f64) -> Vec<WinRateSummary> {
    folds
        .iter()
        .map(|fold| summarise_returns(fold, epsilon))
        .collect()
}

/// Pools every fold's trades into one summary (each trade counted once).
///
/// This is the trade-weighted view: a fold with more closed trades
/// contributes proportionally more to the pooled win rate.
pub fn pooled_summary(folds: &[&[f64]], epsilon: f64) -> WinRateSummary {
    let mut all: Vec<f64> = Vec::new();
    for fold in folds {
        all.extend_from_slice(fold);
    }
    summarise_returns(&all, epsilon)
}

/// Returns the unweighted mean of per-fold win rates.
///
/// Folds with no classified trades are excluded rather than counted as
/// `0.0`. `None` when every fold is empty (or there are no folds).
#[allow(clippy::cast_precision_loss)]
pub fn mean_fold_win_rate(folds: &[&[f64]], epsilon: f64) -> Option<f64> {
    let rates: Vec<f64> = summarise_folds(folds, epsilon)
        .iter()
        .filter_map(|summary| summary.win_rate)
        .collect();
    if rates.is_empty() {
        return None;
    }
    Some(rates.iter().sum::<f64>() / rates.len() as f64)
}

/// Returns the lowest and highest per-fold win rates, if any fold traded.
///
/// A wide spread across folds is a warning that the pooled rate may be
/// carried by a subset of the out-of-sample period.
pub fn fold_win_rate_range(folds: &[&[f64]], epsilon: f64) -> Option<(f64, f64)> {
    let mut range: Option<(f64, f64)> = None;
    for summary in summarise_folds(folds, epsilon) {
        if let Some(rate) = summary.win_rate {
            range = Some(match range {
                None => (rate, rate),
                Some((low, high)) => (low.min(rate), high.max(rate)),
            });
        }
    }
    range
}

/// Returns the fraction of traded folds whose win rate exceeds `threshold`.
///
/// Folds with no classified trades are excluded from both sides. `None`
/// when no fold traded or `threshold` is non-finite. This is a crude
/// consistency check only; a fold can clear a win-rate threshold and
/// still lose money when its losses are larger than its wins.
#[allow(clippy::cast_precision_loss)]
pub fn fraction_folds_above(folds: &[&[f64]], epsilon: f64, threshold: f64) -> Option<f64> {
    if !threshold.is_finite() {
        return None;
    }
    let mut traded = 0usize;
    let mut above = 0usize;
    for summary in summarise_folds(folds, epsilon) {
        if let Some(rate) = summary.win_rate {
            traded = traded.saturating_add(1);
            if rate > threshold {
                above = above.saturating_add(1);
            }
        }
    }
    if traded == 0 {
        return None;
    }
    Some(above as f64 / traded as f64)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_close(actual: Option<f64>, expected: f64) {
        let value = actual.expect("expected a value");
        assert!(
            (value - expected).abs() < 1e-12,
            "expected {expected}, got {value}"
        );
    }

    #[test]
    fn empty_and_non_finite_inputs_yield_no_rate() {
        let empty = summarise_returns(&[], 0.0);
        assert!(empty.is_empty());
        assert_eq!(empty.win_rate, None);
        assert_eq!(empty.decisive_win_rate, None);
        assert_eq!(empty.expectancy_per_trade, None);
        let junk = summarise_returns(&[f64::NAN, f64::INFINITY], 0.0);
        assert_eq!(junk.trades, 0);
        assert_eq!(junk.ignored_non_finite, 2);
        assert_eq!(junk.win_rate, None);
    }

    #[test]
    fn counts_wins_losses_flats_and_sizes() {
        let returns = [0.02, -0.01, 0.04, -0.03, 0.0];
        let summary = summarise_returns(&returns, 0.0);
        assert_eq!(summary.trades, 5);
        assert_eq!(summary.wins, 2);
        assert_eq!(summary.losses, 2);
        assert_eq!(summary.flats, 1);
        assert_close(summary.win_rate, 0.4);
        assert_close(summary.decisive_win_rate, 0.5);
        assert_close(summary.avg_win_return, 0.03);
        assert_close(summary.avg_loss_return, -0.02);
        assert_close(summary.expectancy_per_trade, 0.004);
        assert_close(summary.payoff_ratio(), 1.5);
        assert_close(summary.breakeven_win_rate(), 0.4);
    }

    #[test]
    fn epsilon_marks_near_zero_trades_flat() {
        // A +5bps trade under a 10bps tolerance only covered its costs.
        let returns = [0.0005, -0.0005, 0.002, -0.002];
        let summary = summarise_returns(&returns, 0.001);
        assert_eq!(summary.wins, 1);
        assert_eq!(summary.losses, 1);
        assert_eq!(summary.flats, 2);
        assert_close(summary.win_rate, 0.25);
        // Sign of epsilon is ignored; non-finite epsilon means exact zero.
        assert_eq!(summarise_returns(&returns, -0.001).flats, 2);
        assert_eq!(summarise_returns(&returns, f64::NAN).flats, 0);
    }

    #[test]
    fn all_wins_or_all_losses_have_no_payoff_ratio() {
        let wins = summarise_returns(&[0.01, 0.02], 0.0);
        assert_close(wins.win_rate, 1.0);
        assert_eq!(wins.avg_loss_return, None);
        assert_eq!(wins.payoff_ratio(), None);
        assert_eq!(wins.breakeven_win_rate(), None);
        let losses = summarise_returns(&[-0.01, -0.02], 0.0);
        assert_close(losses.win_rate, 0.0);
        assert_eq!(losses.avg_win_return, None);
        assert_close(losses.expectancy_per_trade, -0.015);
    }

    #[test]
    fn pooled_and_mean_fold_rates_differ_when_folds_uneven() {
        let busy: &[f64] = &[0.01, 0.01, 0.01, -0.01];
        let quiet: &[f64] = &[-0.01];
        let folds: &[&[f64]] = &[busy, quiet];
        // Pooled: 3 wins of 5 trades. Mean fold: (0.75 + 0.0) / 2.
        assert_close(pooled_summary(folds, 0.0).win_rate, 0.6);
        assert_close(mean_fold_win_rate(folds, 0.0), 0.375);
    }

    #[test]
    fn empty_folds_are_kept_but_excluded_from_means() {
        let fold_a: &[f64] = &[0.01, -0.01];
        let fold_b: &[f64] = &[];
        let fold_c: &[f64] = &[0.01, 0.01];
        let folds: &[&[f64]] = &[fold_a, fold_b, fold_c];
        let summaries = summarise_folds(folds, 0.0);
        assert_eq!(summaries.len(), 3);
        assert_eq!(summaries[1].win_rate, None);
        assert_close(mean_fold_win_rate(folds, 0.0), 0.75);
        assert_eq!(mean_fold_win_rate(&[fold_b], 0.0), None);
        assert_eq!(mean_fold_win_rate(&[], 0.0), None);
    }

    #[test]
    fn fold_range_and_consistency_fraction() {
        let fold_a: &[f64] = &[0.01, 0.01, -0.01];
        let fold_b: &[f64] = &[-0.01, -0.02];
        let fold_c: &[f64] = &[0.01];
        let folds: &[&[f64]] = &[fold_a, fold_b, fold_c];
        let (low, high) = fold_win_rate_range(folds, 0.0).expect("range");
        assert!((low - 0.0).abs() < 1e-12);
        assert!((high - 1.0).abs() < 1e-12);
        assert_close(fraction_folds_above(folds, 0.0, 0.5), 2.0 / 3.0);
        assert_eq!(fraction_folds_above(folds, 0.0, f64::NAN), None);
        assert_eq!(fold_win_rate_range(&[], 0.0), None);
    }

    #[test]
    fn high_win_rate_can_still_have_negative_expectancy() {
        // Nine small wins, one large loss: 90% win rate, still losing.
        let mut returns = vec![0.001; 9];
        returns.push(-0.02);
        let summary = summarise_returns(&returns, 0.0);
        assert_close(summary.win_rate, 0.9);
        assert_close(win_rate_from_returns(&returns, 0.0), 0.9);
        let expectancy = summary.expectancy_per_trade.expect("expectancy");
        assert!(expectancy < 0.0);
        let breakeven = summary.breakeven_win_rate().expect("breakeven");
        assert!(breakeven > 0.9);
    }
}
