//! Trade expectancy statistics for backtest results.
//!
//! Expectancy is the average profit or loss per trade:
//!
//! `expectancy = win_rate * avg_win - loss_rate * avg_loss`
//!
//! where `avg_loss` is expressed as a positive magnitude. A positive
//! expectancy means the sample of trades made money on average; it is a
//! description of past (simulated) trades only and is not a promise about
//! future results.
//!
//! All functions are pure, use only the standard library, and tolerate
//! empty input and non-finite values (`NaN`, infinities) without panicking.
//! Non-finite trade results are ignored by the aggregate calculations.

/// Qualitative classification of an expectancy value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Edge {
    /// Expectancy is above the breakeven tolerance.
    Positive,
    /// Expectancy is below the negative breakeven tolerance.
    Negative,
    /// Expectancy is within the breakeven tolerance of zero, or there
    /// were no trades to judge.
    Breakeven,
}

/// Aggregate expectancy statistics computed from a slice of trade PnLs.
///
/// Monetary fields are in whatever unit the input PnLs used (currency,
/// points, or R-multiples). Rates are fractions in `[0.0, 1.0]`.
#[derive(Debug, Clone, PartialEq)]
pub struct ExpectancyReport {
    /// Number of finite trades considered.
    pub trades: usize,
    /// Number of trades with PnL greater than zero.
    pub wins: usize,
    /// Number of trades with PnL less than zero.
    pub losses: usize,
    /// Number of trades with PnL exactly zero.
    pub scratches: usize,
    /// Fraction of trades that were wins.
    pub win_rate: f64,
    /// Fraction of trades that were losses.
    pub loss_rate: f64,
    /// Mean winning PnL; `0.0` when there are no wins.
    pub avg_win: f64,
    /// Mean losing PnL as a positive magnitude; `0.0` when no losses.
    pub avg_loss: f64,
    /// Largest single winning PnL; `0.0` when there are no wins.
    pub largest_win: f64,
    /// Largest single losing PnL as a positive magnitude.
    pub largest_loss: f64,
    /// Sum of all winning PnLs.
    pub gross_profit: f64,
    /// Sum of all losing PnLs as a positive magnitude.
    pub gross_loss: f64,
    /// Sum of all trade PnLs.
    pub total_pnl: f64,
    /// Mean PnL per trade; `0.0` for an empty sample.
    pub expectancy: f64,
    /// `avg_win / avg_loss`; `None` when there are no losses to divide by.
    pub payoff_ratio: Option<f64>,
    /// `gross_profit / gross_loss`; `None` when gross loss is zero.
    pub profit_factor: Option<f64>,
    /// Win rate at which expectancy would be zero given the observed
    /// average win and loss; `None` when both averages are zero.
    pub breakeven_win_rate: Option<f64>,
    /// Population standard deviation of per-trade PnL.
    pub std_dev: f64,
    /// System Quality Number: `sqrt(trades) * expectancy / std_dev`.
    /// `0.0` when the standard deviation is zero.
    pub sqn: f64,
}

impl ExpectancyReport {
    /// Build a report from per-trade PnL values.
    ///
    /// Non-finite entries are skipped. An empty (or all non-finite) slice
    /// yields a zeroed report rather than panicking.
    pub fn from_pnls(pnls: &[f64]) -> Self {
        let mut trades: usize = 0;
        let mut wins: usize = 0;
        let mut losses: usize = 0;
        let mut scratches: usize = 0;
        let mut gross_profit = 0.0_f64;
        let mut gross_loss = 0.0_f64;
        let mut largest_win = 0.0_f64;
        let mut largest_loss = 0.0_f64;

        for &pnl in pnls {
            if !pnl.is_finite() {
                continue;
            }
            trades = trades.saturating_add(1);
            if pnl > 0.0 {
                wins = wins.saturating_add(1);
                gross_profit += pnl;
                if pnl > largest_win {
                    largest_win = pnl;
                }
            } else if pnl < 0.0 {
                losses = losses.saturating_add(1);
                gross_loss += -pnl;
                if -pnl > largest_loss {
                    largest_loss = -pnl;
                }
            } else {
                scratches = scratches.saturating_add(1);
            }
        }

        let total_pnl = gross_profit - gross_loss;
        let count = trades as f64;
        let (win_rate, loss_rate, expectancy) = if trades > 0 {
            (
                wins as f64 / count,
                losses as f64 / count,
                total_pnl / count,
            )
        } else {
            (0.0, 0.0, 0.0)
        };
        let avg_win = if wins > 0 {
            gross_profit / wins as f64
        } else {
            0.0
        };
        let avg_loss = if losses > 0 {
            gross_loss / losses as f64
        } else {
            0.0
        };

        let variance = if trades > 0 {
            let sum_sq: f64 = pnls
                .iter()
                .filter(|pnl| pnl.is_finite())
                .map(|pnl| {
                    let diff = pnl - expectancy;
                    diff * diff
                })
                .sum();
            sum_sq / count
        } else {
            0.0
        };
        let std_dev = variance.max(0.0).sqrt();
        let sqn = if std_dev > 0.0 {
            count.sqrt() * expectancy / std_dev
        } else {
            0.0
        };

        Self {
            trades,
            wins,
            losses,
            scratches,
            win_rate,
            loss_rate,
            avg_win,
            avg_loss,
            largest_win,
            largest_loss,
            gross_profit,
            gross_loss,
            total_pnl,
            expectancy,
            payoff_ratio: ratio(avg_win, avg_loss),
            profit_factor: ratio(gross_profit, gross_loss),
            breakeven_win_rate: breakeven_win_rate(avg_win, avg_loss),
            std_dev,
            sqn,
        }
    }

    /// Classify the expectancy using an absolute `tolerance` around zero.
    ///
    /// A non-finite or negative tolerance is treated as `0.0`.
    pub fn edge(&self, tolerance: f64) -> Edge {
        classify_edge(self.expectancy, tolerance)
    }

    /// Whether expectancy is strictly above `tolerance` (see [`Self::edge`]).
    pub fn has_positive_edge(&self, tolerance: f64) -> bool {
        self.edge(tolerance) == Edge::Positive
    }

    /// Expectancy expressed in units of the average loss (R-style).
    ///
    /// Returns `None` when there is no average loss to normalise by.
    pub fn expectancy_in_avg_loss_units(&self) -> Option<f64> {
        ratio(self.expectancy, self.avg_loss)
    }
}

/// Divide `numerator` by `denominator`, returning `None` unless both are
/// finite and the denominator is strictly positive.
pub fn ratio(numerator: f64, denominator: f64) -> Option<f64> {
    if numerator.is_finite() && denominator.is_finite() && denominator > 0.0 {
        Some(numerator / denominator)
    } else {
        None
    }
}

/// Classify an expectancy value against a breakeven `tolerance`.
///
/// Non-finite expectancy is reported as [`Edge::Breakeven`] (no evidence),
/// and a non-finite or negative tolerance is treated as `0.0`.
pub fn classify_edge(expectancy: f64, tolerance: f64) -> Edge {
    if !expectancy.is_finite() {
        return Edge::Breakeven;
    }
    let tol = if tolerance.is_finite() && tolerance > 0.0 {
        tolerance
    } else {
        0.0
    };
    if expectancy > tol {
        Edge::Positive
    } else if expectancy < -tol {
        Edge::Negative
    } else {
        Edge::Breakeven
    }
}

/// Mean PnL per trade over the finite entries of `pnls`.
///
/// Returns `None` when there are no finite trades.
pub fn expectancy_per_trade(pnls: &[f64]) -> Option<f64> {
    let mut sum = 0.0_f64;
    let mut count: usize = 0;
    for &pnl in pnls {
        if pnl.is_finite() {
            sum += pnl;
            count = count.saturating_add(1);
        }
    }
    if count > 0 {
        Some(sum / count as f64)
    } else {
        None
    }
}

/// Expectancy from summary statistics.
///
/// `win_rate` must be in `[0.0, 1.0]`; `avg_win` and `avg_loss` (a
/// positive magnitude) must be finite and non-negative. Scratch trades are
/// assumed away, so the loss rate is `1.0 - win_rate`. Returns `None` for
/// invalid inputs.
pub fn expectancy_from_stats(win_rate: f64, avg_win: f64, avg_loss: f64) -> Option<f64> {
    if !valid_rate(win_rate) || !valid_magnitude(avg_win) || !valid_magnitude(avg_loss) {
        return None;
    }
    Some(win_rate * avg_win - (1.0 - win_rate) * avg_loss)
}

/// Expectancy in R-multiples from a win rate and payoff ratio.
///
/// With payoff ratio `r` (average win is `r` times the average loss, and
/// one loss is `-1R`), expectancy is `win_rate * r - (1.0 - win_rate)`.
/// Returns `None` for invalid inputs.
pub fn expectancy_in_r(win_rate: f64, payoff_ratio: f64) -> Option<f64> {
    if !valid_rate(win_rate) || !valid_magnitude(payoff_ratio) {
        return None;
    }
    Some(win_rate * payoff_ratio - (1.0 - win_rate))
}

/// Win rate at which expectancy breaks even for the given averages.
///
/// Solves `w * avg_win = (1.0 - w) * avg_loss`, giving
/// `w = avg_loss / (avg_win + avg_loss)`. Returns `None` for invalid
/// inputs or when both averages are zero.
pub fn breakeven_win_rate(avg_win: f64, avg_loss: f64) -> Option<f64> {
    if !valid_magnitude(avg_win) || !valid_magnitude(avg_loss) {
        return None;
    }
    ratio(avg_loss, avg_win + avg_loss)
}

/// Win rate required to reach a target expectancy per trade.
///
/// Solves `w * avg_win - (1.0 - w) * avg_loss = target`. Returns `None`
/// when the inputs are invalid or the required rate falls outside
/// `[0.0, 1.0]` (target unreachable at any win rate).
pub fn required_win_rate(target: f64, avg_win: f64, avg_loss: f64) -> Option<f64> {
    if !target.is_finite() || !valid_magnitude(avg_win) || !valid_magnitude(avg_loss) {
        return None;
    }
    let required = ratio(target + avg_loss, avg_win + avg_loss)?;
    if (0.0..=1.0).contains(&required) {
        Some(required)
    } else {
        None
    }
}

/// Kelly fraction implied by a win rate and payoff ratio.
///
/// `f = win_rate - (1.0 - win_rate) / payoff_ratio`. The result may be
/// negative, which indicates no positive edge under these statistics; it
/// is returned unclamped so callers can see that. Returns `None` for
/// invalid inputs or a zero payoff ratio.
pub fn kelly_fraction(win_rate: f64, payoff_ratio: f64) -> Option<f64> {
    if !valid_rate(win_rate) || !valid_magnitude(payoff_ratio) {
        return None;
    }
    let loss_term = ratio(1.0 - win_rate, payoff_ratio)?;
    Some(win_rate - loss_term)
}

/// Running (cumulative) mean PnL after each finite trade, in input order.
///
/// Non-finite entries are skipped and produce no output element.
pub fn cumulative_expectancy(pnls: &[f64]) -> Vec<f64> {
    let mut out = Vec::new();
    let mut sum = 0.0_f64;
    let mut count: usize = 0;
    for &pnl in pnls {
        if !pnl.is_finite() {
            continue;
        }
        sum += pnl;
        count = count.saturating_add(1);
        out.push(sum / count as f64);
    }
    out
}

/// Mean PnL over each trailing window of `window` finite trades.
///
/// Returns one value per full window. A zero window, or a window larger
/// than the number of finite trades, yields an empty vector.
pub fn rolling_expectancy(pnls: &[f64], window: usize) -> Vec<f64> {
    if window == 0 {
        return Vec::new();
    }
    let finite: Vec<f64> = pnls.iter().copied().filter(|pnl| pnl.is_finite()).collect();
    if window > finite.len() {
        return Vec::new();
    }
    finite
        .windows(window)
        .map(|chunk| chunk.iter().sum::<f64>() / window as f64)
        .collect()
}

/// Whether `value` is a finite fraction in `[0.0, 1.0]`.
pub fn valid_rate(value: f64) -> bool {
    value.is_finite() && (0.0..=1.0).contains(&value)
}

/// Whether `value` is a finite, non-negative magnitude.
pub fn valid_magnitude(value: f64) -> bool {
    value.is_finite() && value >= 0.0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approx(actual: f64, expected: f64) {
        assert!(
            (actual - expected).abs() < 1e-9,
            "expected {expected}, got {actual}"
        );
    }

    #[test]
    fn report_matches_hand_computed_values() {
        // Wins: 100, 50, 150 (avg 100). Losses: -40, -60 (avg 50).
        let report = ExpectancyReport::from_pnls(&[100.0, -40.0, 50.0, -60.0, 150.0, 0.0]);
        assert_eq!(report.trades, 6);
        assert_eq!(report.wins, 3);
        assert_eq!(report.losses, 2);
        assert_eq!(report.scratches, 1);
        approx(report.win_rate, 0.5);
        approx(report.avg_win, 100.0);
        approx(report.avg_loss, 50.0);
        approx(report.gross_profit, 300.0);
        approx(report.gross_loss, 100.0);
        approx(report.total_pnl, 200.0);
        approx(report.expectancy, 200.0 / 6.0);
        approx(report.largest_win, 150.0);
        approx(report.largest_loss, 60.0);
        approx(report.payoff_ratio.unwrap(), 2.0);
        approx(report.profit_factor.unwrap(), 3.0);
        approx(report.breakeven_win_rate.unwrap(), 50.0 / 150.0);
        assert_eq!(report.edge(0.01), Edge::Positive);
        assert!(report.has_positive_edge(0.01));
        approx(report.expectancy_in_avg_loss_units().unwrap(), 2.0 / 3.0);
    }

    #[test]
    fn empty_and_non_finite_inputs_do_not_panic() {
        let report = ExpectancyReport::from_pnls(&[]);
        assert_eq!(report.trades, 0);
        approx(report.expectancy, 0.0);
        assert_eq!(report.payoff_ratio, None);
        assert_eq!(report.edge(0.0), Edge::Breakeven);

        let report = ExpectancyReport::from_pnls(&[f64::NAN, f64::INFINITY, -10.0]);
        assert_eq!(report.trades, 1);
        assert_eq!(report.losses, 1);
        approx(report.expectancy, -10.0);
        assert_eq!(report.edge(0.01), Edge::Negative);
        assert_eq!(expectancy_per_trade(&[]), None);
        assert_eq!(expectancy_per_trade(&[f64::NAN]), None);
        approx(expectancy_per_trade(&[10.0, -4.0]).unwrap(), 3.0);
    }

    #[test]
    fn stat_formulas_agree_with_each_other() {
        // 40% wins, avg win 200, avg loss 100 -> 80 - 60 = 20 per trade.
        approx(expectancy_from_stats(0.4, 200.0, 100.0).unwrap(), 20.0);
        approx(expectancy_in_r(0.4, 2.0).unwrap(), 0.2);
        approx(breakeven_win_rate(200.0, 100.0).unwrap(), 1.0 / 3.0);
        // At the breakeven win rate, expectancy is zero.
        let w = breakeven_win_rate(200.0, 100.0).unwrap();
        approx(expectancy_from_stats(w, 200.0, 100.0).unwrap(), 0.0);
        // Reaching +20/trade needs exactly the 40% win rate above.
        approx(required_win_rate(20.0, 200.0, 100.0).unwrap(), 0.4);
        // Kelly: 0.4 - 0.6 / 2 = 0.1.
        approx(kelly_fraction(0.4, 2.0).unwrap(), 0.1);
    }

    #[test]
    fn invalid_stat_inputs_are_rejected() {
        assert_eq!(expectancy_from_stats(1.5, 100.0, 50.0), None);
        assert_eq!(expectancy_from_stats(0.5, -100.0, 50.0), None);
        assert_eq!(expectancy_in_r(f64::NAN, 2.0), None);
        assert_eq!(breakeven_win_rate(0.0, 0.0), None);
        assert_eq!(kelly_fraction(0.5, 0.0), None);
        // Target above the average win is unreachable even at 100% wins.
        assert_eq!(required_win_rate(250.0, 200.0, 100.0), None);
        assert_eq!(classify_edge(f64::NAN, 0.1), Edge::Breakeven);
        assert_eq!(classify_edge(0.05, 0.1), Edge::Breakeven);
        assert_eq!(classify_edge(-0.05, -1.0), Edge::Negative);
    }

    #[test]
    fn cumulative_and_rolling_expectancy() {
        let pnls = [10.0, -4.0, 6.0, -12.0];
        let cumulative = cumulative_expectancy(&pnls);
        assert_eq!(cumulative.len(), 4);
        approx(cumulative[0], 10.0);
        approx(cumulative[1], 3.0);
        approx(cumulative[3], 0.0);

        let rolling = rolling_expectancy(&pnls, 2);
        assert_eq!(rolling.len(), 3);
        approx(rolling[0], 3.0);
        approx(rolling[1], 1.0);
        approx(rolling[2], -3.0);

        assert!(rolling_expectancy(&pnls, 0).is_empty());
        assert!(rolling_expectancy(&pnls, 5).is_empty());
        assert!(cumulative_expectancy(&[]).is_empty());
    }

    #[test]
    fn sqn_is_zero_without_variance_and_signed_otherwise() {
        let flat = ExpectancyReport::from_pnls(&[5.0, 5.0, 5.0]);
        approx(flat.std_dev, 0.0);
        approx(flat.sqn, 0.0);
        assert_eq!(flat.profit_factor, None);

        let mixed = ExpectancyReport::from_pnls(&[10.0, -5.0, 10.0, -5.0]);
        assert!(mixed.sqn > 0.0);
        approx(mixed.expectancy, 2.5);
    }
}
