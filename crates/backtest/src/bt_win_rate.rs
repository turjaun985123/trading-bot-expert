//! Win rate and streak analysis for backtest trade sequences.
//!
//! This module is fully self-contained (standard library only) and makes no
//! assumptions about the market, instrument, or strategy that produced the
//! trades. A trade is reduced to a [`TradeOutcome`] — win, loss, or
//! breakeven — either supplied directly or classified from a profit/loss
//! value with [`classify_pnl`].
//!
//! On top of that classification the module provides:
//!
//! * overall, decisive-only, and rolling win rates;
//! * run-length streaks (longest, current, and average streak lengths);
//! * the break-even win rate implied by average win/loss sizes; and
//! * a Wilson score confidence interval for the win rate, which behaves
//!   sensibly for the small trade counts typical of a backtest.
//!
//! Empty inputs never panic: rates over zero trades are `0.0`, streak
//! queries return `0` or `None`, and interval queries return `None`.
//! Nothing here is a claim about future performance; these are descriptive
//! statistics over trades that already happened.

/// The classified result of a single closed trade.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum TradeOutcome {
    /// The trade made money (beyond the breakeven tolerance).
    Win,
    /// The trade lost money (beyond the breakeven tolerance).
    Loss,
    /// The trade was flat within the breakeven tolerance.
    #[default]
    Breakeven,
}

impl TradeOutcome {
    /// Returns `true` when this outcome is a win.
    pub fn is_win(self) -> bool {
        matches!(self, TradeOutcome::Win)
    }

    /// Returns `true` when this outcome is a loss.
    pub fn is_loss(self) -> bool {
        matches!(self, TradeOutcome::Loss)
    }

    /// Returns `true` when this outcome is breakeven.
    pub fn is_breakeven(self) -> bool {
        matches!(self, TradeOutcome::Breakeven)
    }

    /// Returns `true` for wins and losses, `false` for breakeven trades.
    ///
    /// Decisive trades are the denominator of the decisive win rate, which
    /// ignores flat trades instead of counting them against the strategy.
    pub fn is_decisive(self) -> bool {
        !self.is_breakeven()
    }
}

/// A maximal run of consecutive trades with the same outcome.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Streak {
    /// The outcome repeated throughout the run.
    pub outcome: TradeOutcome,
    /// Number of consecutive trades in the run (always at least 1).
    pub len: usize,
    /// Index of the first trade of the run within the input sequence.
    pub start_index: usize,
}

impl Streak {
    /// Returns the index one past the last trade of the run.
    pub fn end_index_exclusive(&self) -> usize {
        self.start_index.saturating_add(self.len)
    }
}

/// Aggregate win-rate and streak statistics over a trade sequence.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct WinRateStats {
    /// Total number of trades, including breakeven trades.
    pub total: usize,
    /// Number of winning trades.
    pub wins: usize,
    /// Number of losing trades.
    pub losses: usize,
    /// Number of breakeven trades.
    pub breakevens: usize,
    /// Wins divided by all trades, in `[0.0, 1.0]` (`0.0` when empty).
    pub win_rate: f64,
    /// Losses divided by all trades, in `[0.0, 1.0]` (`0.0` when empty).
    pub loss_rate: f64,
    /// Breakeven trades divided by all trades (`0.0` when empty).
    pub breakeven_rate: f64,
    /// Wins divided by wins plus losses, ignoring breakeven trades.
    pub decisive_win_rate: f64,
    /// Length of the longest run of consecutive wins.
    pub longest_win_streak: usize,
    /// Length of the longest run of consecutive losses.
    pub longest_loss_streak: usize,
    /// Length of the longest run of consecutive breakeven trades.
    pub longest_breakeven_streak: usize,
    /// Number of separate winning streaks.
    pub win_streak_count: usize,
    /// Number of separate losing streaks.
    pub loss_streak_count: usize,
    /// Mean length of a winning streak (`0.0` when there are no wins).
    pub average_win_streak: f64,
    /// Mean length of a losing streak (`0.0` when there are no losses).
    pub average_loss_streak: f64,
    /// The streak the sequence ends with, or `None` when empty.
    pub current_streak: Option<Streak>,
}

impl WinRateStats {
    /// Returns `true` when the statistics cover zero trades.
    pub fn is_empty(&self) -> bool {
        self.total == 0
    }

    /// Returns the number of decisive (non-breakeven) trades.
    pub fn decisive_total(&self) -> usize {
        self.wins.saturating_add(self.losses)
    }
}

/// A confidence interval for a win rate, as produced by [`wilson_interval`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ConfidenceInterval {
    /// Lower bound of the interval, in `[0.0, 1.0]`.
    pub lower: f64,
    /// Upper bound of the interval, in `[0.0, 1.0]`.
    pub upper: f64,
    /// Centre of the interval (the Wilson-adjusted estimate).
    pub center: f64,
    /// Number of wins the interval was computed from.
    pub wins: usize,
    /// Total number of trades the interval was computed from.
    pub total: usize,
}

impl ConfidenceInterval {
    /// Returns the width of the interval (`upper - lower`).
    pub fn width(&self) -> f64 {
        (self.upper - self.lower).max(0.0)
    }
}

/// Classifies a profit/loss value as a win, loss, or breakeven trade.
///
/// Values within `epsilon` of zero (inclusive) are breakeven, which lets a
/// caller treat trades that merely covered their fees as flat. The sign of
/// `epsilon` is ignored. A non-finite `pnl` (NaN or infinite) or a
/// non-finite `epsilon` never panics: non-finite PnL is classified as
/// breakeven, and a non-finite epsilon is treated as `0.0`.
pub fn classify_pnl(pnl: f64, epsilon: f64) -> TradeOutcome {
    if !pnl.is_finite() {
        return TradeOutcome::Breakeven;
    }
    let tolerance = if epsilon.is_finite() {
        epsilon.abs()
    } else {
        0.0
    };
    if pnl > tolerance {
        TradeOutcome::Win
    } else if pnl < -tolerance {
        TradeOutcome::Loss
    } else {
        TradeOutcome::Breakeven
    }
}

/// Classifies every profit/loss value in `pnls`, preserving order.
///
/// See [`classify_pnl`] for the meaning of `epsilon`.
pub fn outcomes_from_pnls(pnls: &[f64], epsilon: f64) -> Vec<TradeOutcome> {
    pnls.iter().map(|&pnl| classify_pnl(pnl, epsilon)).collect()
}

/// Returns `numerator / denominator` as a rate in `[0.0, 1.0]`.
///
/// A zero denominator yields `0.0` rather than NaN, and a numerator larger
/// than the denominator is clamped to `1.0`.
#[allow(clippy::cast_precision_loss)]
pub fn rate(numerator: usize, denominator: usize) -> f64 {
    if denominator == 0 {
        return 0.0;
    }
    (numerator as f64 / denominator as f64).clamp(0.0, 1.0)
}

/// Counts how many trades in `outcomes` equal `target`.
pub fn count_outcome(outcomes: &[TradeOutcome], target: TradeOutcome) -> usize {
    outcomes
        .iter()
        .filter(|&&outcome| outcome == target)
        .count()
}

/// Returns wins divided by all trades (`0.0` for an empty sequence).
pub fn win_rate(outcomes: &[TradeOutcome]) -> f64 {
    rate(count_outcome(outcomes, TradeOutcome::Win), outcomes.len())
}

/// Returns losses divided by all trades (`0.0` for an empty sequence).
pub fn loss_rate(outcomes: &[TradeOutcome]) -> f64 {
    rate(count_outcome(outcomes, TradeOutcome::Loss), outcomes.len())
}

/// Returns breakeven trades divided by all trades (`0.0` when empty).
pub fn breakeven_rate(outcomes: &[TradeOutcome]) -> f64 {
    rate(
        count_outcome(outcomes, TradeOutcome::Breakeven),
        outcomes.len(),
    )
}

/// Returns wins divided by decisive trades (wins plus losses).
///
/// Breakeven trades are excluded from both sides. The result is `0.0` when
/// there are no decisive trades.
pub fn decisive_win_rate(outcomes: &[TradeOutcome]) -> f64 {
    let wins = count_outcome(outcomes, TradeOutcome::Win);
    let losses = count_outcome(outcomes, TradeOutcome::Loss);
    rate(wins, wins.saturating_add(losses))
}

/// Splits `outcomes` into maximal runs of equal consecutive outcomes.
///
/// The returned streaks cover the whole sequence in order and their lengths
/// sum to `outcomes.len()`. An empty sequence yields an empty vector.
pub fn streaks(outcomes: &[TradeOutcome]) -> Vec<Streak> {
    let mut runs: Vec<Streak> = Vec::new();
    for (index, &outcome) in outcomes.iter().enumerate() {
        match runs.last_mut() {
            Some(last) if last.outcome == outcome => {
                last.len = last.len.saturating_add(1);
            }
            _ => runs.push(Streak {
                outcome,
                len: 1,
                start_index: index,
            }),
        }
    }
    runs
}

/// Returns the streaks of one outcome kind, in sequence order.
pub fn streaks_of_kind(outcomes: &[TradeOutcome], target: TradeOutcome) -> Vec<Streak> {
    streaks(outcomes)
        .into_iter()
        .filter(|streak| streak.outcome == target)
        .collect()
}

/// Returns the length of the longest run of `target` outcomes (`0` if none).
pub fn longest_streak(outcomes: &[TradeOutcome], target: TradeOutcome) -> usize {
    streaks(outcomes)
        .iter()
        .filter(|streak| streak.outcome == target)
        .map(|streak| streak.len)
        .max()
        .unwrap_or(0)
}

/// Returns how many separate streaks of `target` outcomes occur.
pub fn count_streaks(outcomes: &[TradeOutcome], target: TradeOutcome) -> usize {
    streaks(outcomes)
        .iter()
        .filter(|streak| streak.outcome == target)
        .count()
}

/// Returns the mean length of a streak of `target` outcomes.
///
/// The result is `0.0` when no such streak exists.
#[allow(clippy::cast_precision_loss)]
pub fn average_streak_len(outcomes: &[TradeOutcome], target: TradeOutcome) -> f64 {
    let runs = streaks_of_kind(outcomes, target);
    if runs.is_empty() {
        return 0.0;
    }
    let total_len: usize = runs
        .iter()
        .fold(0usize, |acc, streak| acc.saturating_add(streak.len));
    total_len as f64 / runs.len() as f64
}

/// Returns the streak the sequence currently ends with, if any.
///
/// This is the run containing the final trade, which is what a live or
/// paper-trading view would report as the "current streak".
pub fn current_streak(outcomes: &[TradeOutcome]) -> Option<Streak> {
    streaks(outcomes).last().copied()
}

/// Computes the win rate over each sliding window of `window` trades.
///
/// The result has `outcomes.len() - window + 1` entries, one per window
/// position, in order. It is empty when `window` is zero or larger than the
/// sequence. Breakeven trades count in the denominator, matching
/// [`win_rate`].
pub fn rolling_win_rate(outcomes: &[TradeOutcome], window: usize) -> Vec<f64> {
    if window == 0 || window > outcomes.len() {
        return Vec::new();
    }
    let mut wins = count_outcome(&outcomes[..window], TradeOutcome::Win);
    let mut rates = Vec::with_capacity(outcomes.len() - window + 1);
    rates.push(rate(wins, window));
    for index in window..outcomes.len() {
        if outcomes[index - window].is_win() {
            wins = wins.saturating_sub(1);
        }
        if outcomes[index].is_win() {
            wins = wins.saturating_add(1);
        }
        rates.push(rate(wins, window));
    }
    rates
}

/// Returns the win rate needed to break even given average win/loss sizes.
///
/// With average win `W` and average loss magnitude `L`, expectancy is zero
/// when the win rate equals `L / (W + L)`. The sign of `average_loss` is
/// ignored, so it may be passed as a positive magnitude or a negative PnL.
/// Returns `None` when either input is non-finite or not positive in
/// magnitude, since the break-even rate is then undefined.
pub fn required_win_rate(average_win: f64, average_loss: f64) -> Option<f64> {
    if !average_win.is_finite() || !average_loss.is_finite() {
        return None;
    }
    let win = average_win.abs();
    let loss = average_loss.abs();
    if win <= 0.0 || loss <= 0.0 {
        return None;
    }
    Some((loss / (win + loss)).clamp(0.0, 1.0))
}

/// Returns the break-even win rate implied by a sequence of PnL values.
///
/// Average win and average loss magnitude are computed from the trades that
/// [`classify_pnl`] marks as wins and losses under `epsilon`; breakeven and
/// non-finite values are ignored. Returns `None` when there is no winning
/// or no losing trade to average.
#[allow(clippy::cast_precision_loss)]
pub fn required_win_rate_from_pnls(pnls: &[f64], epsilon: f64) -> Option<f64> {
    let mut win_sum = 0.0_f64;
    let mut win_count = 0usize;
    let mut loss_sum = 0.0_f64;
    let mut loss_count = 0usize;
    for &pnl in pnls {
        match classify_pnl(pnl, epsilon) {
            TradeOutcome::Win => {
                win_sum += pnl;
                win_count = win_count.saturating_add(1);
            }
            TradeOutcome::Loss => {
                loss_sum += pnl.abs();
                loss_count = loss_count.saturating_add(1);
            }
            TradeOutcome::Breakeven => {}
        }
    }
    if win_count == 0 || loss_count == 0 {
        return None;
    }
    required_win_rate(win_sum / win_count as f64, loss_sum / loss_count as f64)
}

/// Computes a Wilson score confidence interval for a win rate.
///
/// `z` is the normal quantile for the desired confidence level (for
/// example `1.96` for roughly 95%). The Wilson interval stays inside
/// `[0.0, 1.0]` and remains meaningful for small samples and extreme win
/// rates, unlike the plain normal approximation. Returns `None` when
/// `total` is zero, `wins` exceeds `total`, or `z` is negative or
/// non-finite.
#[allow(clippy::cast_precision_loss)]
pub fn wilson_interval(wins: usize, total: usize, z: f64) -> Option<ConfidenceInterval> {
    if total == 0 || wins > total || !z.is_finite() || z < 0.0 {
        return None;
    }
    let n = total as f64;
    let p = wins as f64 / n;
    let z_squared = z * z;
    let denominator = 1.0 + z_squared / n;
    let center = (p + z_squared / (2.0 * n)) / denominator;
    let margin = z * ((p * (1.0 - p) + z_squared / (4.0 * n)) / n).sqrt() / denominator;
    Some(ConfidenceInterval {
        lower: (center - margin).clamp(0.0, 1.0),
        upper: (center + margin).clamp(0.0, 1.0),
        center: center.clamp(0.0, 1.0),
        wins,
        total,
    })
}

/// Computes a Wilson interval for the win rate of a trade sequence.
///
/// Breakeven trades count toward the total, matching [`win_rate`]. See
/// [`wilson_interval`] for the meaning of `z`. Returns `None` for an empty
/// sequence or an invalid `z`.
pub fn win_rate_confidence_interval(
    outcomes: &[TradeOutcome],
    z: f64,
) -> Option<ConfidenceInterval> {
    wilson_interval(
        count_outcome(outcomes, TradeOutcome::Win),
        outcomes.len(),
        z,
    )
}

/// Computes the full set of win-rate and streak statistics for `outcomes`.
#[allow(clippy::cast_precision_loss)]
pub fn compute_stats(outcomes: &[TradeOutcome]) -> WinRateStats {
    let wins = count_outcome(outcomes, TradeOutcome::Win);
    let losses = count_outcome(outcomes, TradeOutcome::Loss);
    let breakevens = count_outcome(outcomes, TradeOutcome::Breakeven);
    let win_streak_count = count_streaks(outcomes, TradeOutcome::Win);
    let loss_streak_count = count_streaks(outcomes, TradeOutcome::Loss);
    let average_win_streak = if win_streak_count == 0 {
        0.0
    } else {
        wins as f64 / win_streak_count as f64
    };
    let average_loss_streak = if loss_streak_count == 0 {
        0.0
    } else {
        losses as f64 / loss_streak_count as f64
    };
    WinRateStats {
        total: outcomes.len(),
        wins,
        losses,
        breakevens,
        win_rate: rate(wins, outcomes.len()),
        loss_rate: rate(losses, outcomes.len()),
        breakeven_rate: rate(breakevens, outcomes.len()),
        decisive_win_rate: rate(wins, wins.saturating_add(losses)),
        longest_win_streak: longest_streak(outcomes, TradeOutcome::Win),
        longest_loss_streak: longest_streak(outcomes, TradeOutcome::Loss),
        longest_breakeven_streak: longest_streak(outcomes, TradeOutcome::Breakeven),
        win_streak_count,
        loss_streak_count,
        average_win_streak,
        average_loss_streak,
        current_streak: current_streak(outcomes),
    }
}

/// Computes win-rate and streak statistics directly from PnL values.
///
/// Trades are classified with [`classify_pnl`] under `epsilon` first; see
/// that function for how flat and non-finite values are handled.
pub fn compute_stats_from_pnls(pnls: &[f64], epsilon: f64) -> WinRateStats {
    compute_stats(&outcomes_from_pnls(pnls, epsilon))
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
    fn classify_pnl_respects_epsilon_and_non_finite_values() {
        assert_eq!(classify_pnl(10.0, 0.5), TradeOutcome::Win);
        assert_eq!(classify_pnl(-10.0, 0.5), TradeOutcome::Loss);
        assert_eq!(classify_pnl(0.5, 0.5), TradeOutcome::Breakeven);
        assert_eq!(classify_pnl(-0.25, -0.5), TradeOutcome::Breakeven);
        assert_eq!(classify_pnl(f64::NAN, 0.0), TradeOutcome::Breakeven);
        assert_eq!(classify_pnl(f64::INFINITY, 0.0), TradeOutcome::Breakeven);
        assert_eq!(classify_pnl(1.0, f64::NAN), TradeOutcome::Win);
    }

    #[test]
    fn empty_sequence_yields_zeroed_stats() {
        let stats = compute_stats(&[]);
        assert!(stats.is_empty());
        assert_eq!(stats.total, 0);
        assert_close(stats.win_rate, 0.0);
        assert_close(stats.decisive_win_rate, 0.0);
        assert_eq!(stats.longest_win_streak, 0);
        assert_eq!(stats.current_streak, None);
        assert!(streaks(&[]).is_empty());
        assert_eq!(current_streak(&[]), None);
        assert!(rolling_win_rate(&[], 3).is_empty());
        assert_eq!(win_rate_confidence_interval(&[], 1.96), None);
    }

    #[test]
    fn stats_count_rates_and_streaks() {
        use TradeOutcome::{Breakeven, Loss, Win};
        let outcomes = [Win, Win, Loss, Win, Breakeven, Loss, Loss, Loss, Win];
        let stats = compute_stats(&outcomes);
        assert_eq!(stats.total, 9);
        assert_eq!(stats.wins, 4);
        assert_eq!(stats.losses, 4);
        assert_eq!(stats.breakevens, 1);
        assert_eq!(stats.decisive_total(), 8);
        assert_close(stats.win_rate, 4.0 / 9.0);
        assert_close(stats.decisive_win_rate, 0.5);
        assert_eq!(stats.longest_win_streak, 2);
        assert_eq!(stats.longest_loss_streak, 3);
        assert_eq!(stats.longest_breakeven_streak, 1);
        assert_eq!(stats.win_streak_count, 3);
        assert_eq!(stats.loss_streak_count, 2);
        assert_close(stats.average_win_streak, 4.0 / 3.0);
        assert_close(stats.average_loss_streak, 2.0);
        let expected = Streak {
            outcome: Win,
            len: 1,
            start_index: 8,
        };
        assert_eq!(stats.current_streak, Some(expected));
    }

    #[test]
    fn streaks_cover_the_whole_sequence() {
        use TradeOutcome::{Loss, Win};
        let outcomes = [Loss, Loss, Win, Loss];
        let runs = streaks(&outcomes);
        assert_eq!(runs.len(), 3);
        assert_eq!(runs[0].start_index, 0);
        assert_eq!(runs[0].len, 2);
        assert_eq!(runs[0].end_index_exclusive(), 2);
        assert_eq!(runs[2].start_index, 3);
        let covered: usize = runs.iter().map(|streak| streak.len).sum();
        assert_eq!(covered, outcomes.len());
        assert_eq!(longest_streak(&outcomes, Loss), 2);
        assert_eq!(count_streaks(&outcomes, Loss), 2);
        assert_close(average_streak_len(&outcomes, Loss), 1.5);
        assert_close(average_streak_len(&outcomes, TradeOutcome::Breakeven), 0.0);
    }

    #[test]
    fn rolling_win_rate_slides_and_rejects_bad_windows() {
        use TradeOutcome::{Loss, Win};
        let outcomes = [Win, Loss, Win, Win, Loss];
        let rolling = rolling_win_rate(&outcomes, 3);
        assert_eq!(rolling.len(), 3);
        assert_close(rolling[0], 2.0 / 3.0);
        assert_close(rolling[1], 2.0 / 3.0);
        assert_close(rolling[2], 2.0 / 3.0);
        assert!(rolling_win_rate(&outcomes, 0).is_empty());
        assert!(rolling_win_rate(&outcomes, 6).is_empty());
        let whole = rolling_win_rate(&outcomes, 5);
        assert_eq!(whole.len(), 1);
        assert_close(whole[0], win_rate(&outcomes));
    }

    #[test]
    fn required_win_rate_matches_expectancy_break_even() {
        // Winning twice the average loss only needs a one-in-three hit rate.
        assert_close(required_win_rate(200.0, 100.0).unwrap_or(-1.0), 1.0 / 3.0);
        assert_close(required_win_rate(200.0, -100.0).unwrap_or(-1.0), 1.0 / 3.0);
        assert_eq!(required_win_rate(0.0, 100.0), None);
        assert_eq!(required_win_rate(100.0, f64::NAN), None);

        let pnls = [300.0, -100.0, 100.0, -100.0, 0.0];
        // Average win 200, average loss 100, flat trade ignored.
        let required = required_win_rate_from_pnls(&pnls, 0.0).unwrap_or(-1.0);
        assert_close(required, 1.0 / 3.0);
        assert_eq!(required_win_rate_from_pnls(&[1.0, 2.0], 0.0), None);
        assert_eq!(required_win_rate_from_pnls(&[], 0.0), None);
    }

    #[test]
    fn wilson_interval_shrinks_with_more_trades() {
        let small = wilson_interval(6, 10, 1.96).expect("valid interval");
        let large = wilson_interval(600, 1000, 1.96).expect("valid interval");
        assert!(small.lower < 0.6 && small.upper > 0.6);
        assert!(large.lower < 0.6 && large.upper > 0.6);
        assert!(large.width() < small.width());
        assert!(small.lower >= 0.0 && small.upper <= 1.0);
        assert_eq!(wilson_interval(0, 0, 1.96), None);
        assert_eq!(wilson_interval(11, 10, 1.96), None);
        assert_eq!(wilson_interval(5, 10, -1.0), None);
        // A perfect record still has a lower bound below 1.0.
        let perfect = wilson_interval(10, 10, 1.96).expect("valid interval");
        assert!(perfect.lower < 1.0);
        assert_close(perfect.upper, 1.0);
    }

    #[test]
    fn stats_from_pnls_classifies_then_aggregates() {
        let pnls = [50.0, 25.0, -10.0, 0.01, -5.0];
        let stats = compute_stats_from_pnls(&pnls, 0.1);
        assert_eq!(stats.wins, 2);
        assert_eq!(stats.losses, 2);
        assert_eq!(stats.breakevens, 1);
        assert_eq!(stats.longest_win_streak, 2);
        assert_close(stats.win_rate, 0.4);
        let outcomes = outcomes_from_pnls(&pnls, 0.1);
        assert_close(loss_rate(&outcomes), 0.4);
        assert_close(breakeven_rate(&outcomes), 0.2);
        assert_close(decisive_win_rate(&outcomes), 0.5);
    }
}
