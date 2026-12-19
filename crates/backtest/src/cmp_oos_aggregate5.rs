//! Aggregating out-of-sample (OOS) walk-forward folds for one strategy.
//!
//! Step 5 compares MA crossover, RSI mean-reversion, RSI plus a regime
//! filter, and buy-and-hold over 47 folds (train 30d / test 7d / step 7d,
//! parameters selected on train only). Each fold arrives here already
//! reduced to its net test-window return fraction (after fees and
//! slippage), its closed-trade count, and how many of those trades won.
//! This module only aggregates: it compounds fold returns in fold order,
//! totals trades and wins, and counts positive, negative, and flat folds.
//!
//! The pass gate is exactly "compounded OOS return is positive after
//! costs" — a statement about this recorded window only, not a
//! profitability claim. Long-only unleveraged folds cannot return
//! less than `-1.0`, so anything below that is rejected as bad input.

/// One fold's OOS outcome: net return fraction and closed-trade tally.
///
/// `net_return` is a fraction (`0.02` means +2%), net of the costs the
/// caller applied. A win is a closed trade whose net return was
/// positive; breakeven and losing trades both count as non-wins, so
/// `wins <= trades` must hold.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OosFoldOutcome5 {
    /// Chronological fold index; must strictly increase across a slice.
    pub fold_index: usize,
    /// Net OOS return fraction for the fold, in `[-1.0, ..)`.
    pub net_return: f64,
    /// Closed trades taken inside the fold's test window.
    pub trades: u64,
    /// Of those trades, how many closed with a positive net return.
    pub wins: u64,
}

impl OosFoldOutcome5 {
    /// Creates a fold outcome from its index, net return, and tally.
    pub fn new(fold_index: usize, net_return: f64, trades: u64, wins: u64) -> Self {
        Self {
            fold_index,
            net_return,
            trades,
            wins,
        }
    }

    /// Builds a fold outcome from per-trade net return fractions.
    ///
    /// The fold return compounds the trades (`prod(1 + r) - 1`),
    /// assuming each trade reinvests the whole equity; callers with an
    /// equity-curve fold return should use [`OosFoldOutcome5::new`]
    /// instead. An empty slice is a flat, tradeless fold. Returns
    /// `None` on a non-finite, below-`-1.0`, or overflowing return.
    pub fn from_trade_returns(fold_index: usize, trade_returns: &[f64]) -> Option<Self> {
        let mut multiplier = 1.0_f64;
        let mut wins = 0_u64;
        for value in trade_returns {
            if !value.is_finite() || *value < -1.0 {
                return None;
            }
            multiplier *= 1.0 + value;
            if !multiplier.is_finite() {
                return None;
            }
            if *value > 0.0 {
                wins += 1;
            }
        }
        Some(Self::new(
            fold_index,
            multiplier - 1.0,
            trade_returns.len() as u64,
            wins,
        ))
    }

    /// Whether this fold's net return was strictly positive.
    pub fn is_positive(&self) -> bool {
        self.net_return > 0.0
    }
}

/// Why OOS aggregation could not be performed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OosAggregateError5 {
    /// No folds were supplied; an empty aggregate has no verdict.
    Empty,
    /// A fold index repeated or went backwards, risking double-counts.
    OutOfOrderFold { fold_index: usize },
    /// A fold return was NaN or infinite.
    NonFiniteReturn { fold_index: usize },
    /// A fold return was below `-1.0`, impossible long-only unleveraged.
    ReturnBelowMinusOne { fold_index: usize },
    /// Wins exceeded trades in a fold.
    WinsExceedTrades { fold_index: usize },
    /// Compounding or a tally overflowed its numeric range.
    Overflow { fold_index: usize },
}

/// The aggregate of one strategy's OOS folds, in fold order.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OosAggregate5 {
    /// Number of folds aggregated.
    pub folds: usize,
    /// Compounded OOS return fraction: `prod(1 + r) - 1`.
    pub compounded_return: f64,
    /// Final equity per unit of starting equity: `1 + compounded`.
    pub equity_multiplier: f64,
    /// Arithmetic mean of fold returns (not compounded; for context).
    pub mean_fold_return: f64,
    /// Best single fold return fraction.
    pub best_fold_return: f64,
    /// Worst single fold return fraction.
    pub worst_fold_return: f64,
    /// Total closed trades across all folds.
    pub total_trades: u64,
    /// Total winning trades across all folds.
    pub total_wins: u64,
    /// Total non-winning (losing or breakeven) trades.
    pub total_non_wins: u64,
    /// Folds whose net return was strictly positive.
    pub positive_folds: usize,
    /// Folds whose net return was strictly negative.
    pub negative_folds: usize,
    /// Folds whose net return was exactly zero (often tradeless).
    pub flat_folds: usize,
    /// Whether equity reached zero in some fold and stayed there.
    pub ruined: bool,
}

impl OosAggregate5 {
    /// The Step 5 pass gate: compounded OOS return positive after
    /// costs. Recorded-window only; not evidence of future profit.
    pub fn passes_gate(&self) -> bool {
        self.compounded_return > 0.0
    }

    /// Winning share of closed trades, or `None` if there were none.
    pub fn win_rate(&self) -> Option<f64> {
        if self.total_trades == 0 {
            None
        } else {
            Some(self.total_wins as f64 / self.total_trades as f64)
        }
    }

    /// Share of folds that were positive, in `[0.0, 1.0]`.
    pub fn positive_fold_fraction(&self) -> f64 {
        self.positive_folds as f64 / self.folds as f64
    }

    /// Mean closed trades per fold.
    pub fn trades_per_fold(&self) -> f64 {
        self.total_trades as f64 / self.folds as f64
    }
}

/// Aggregates one strategy's OOS folds in the order supplied.
///
/// Fold indices must strictly increase so a fold cannot be counted
/// twice or out of sequence. Once a fold returns `-1.0` the equity
/// multiplier stays at zero (ruin), but later folds still contribute
/// their trade tallies and positive/negative/flat classification, so
/// the counts always describe every fold supplied.
pub fn aggregate_oos5(folds: &[OosFoldOutcome5]) -> Result<OosAggregate5, OosAggregateError5> {
    if folds.is_empty() {
        return Err(OosAggregateError5::Empty);
    }
    let mut multiplier = 1.0_f64;
    let mut return_sum = 0.0_f64;
    let mut best = f64::NEG_INFINITY;
    let mut worst = f64::INFINITY;
    let (mut trades, mut wins) = (0_u64, 0_u64);
    let (mut positive, mut negative, mut flat) = (0_usize, 0_usize, 0_usize);
    let mut previous: Option<usize> = None;
    let mut ruined = false;
    for fold in folds {
        if previous.is_some_and(|prev| fold.fold_index <= prev) {
            return Err(OosAggregateError5::OutOfOrderFold {
                fold_index: fold.fold_index,
            });
        }
        previous = Some(fold.fold_index);
        if !fold.net_return.is_finite() {
            return Err(OosAggregateError5::NonFiniteReturn {
                fold_index: fold.fold_index,
            });
        }
        if fold.net_return < -1.0 {
            return Err(OosAggregateError5::ReturnBelowMinusOne {
                fold_index: fold.fold_index,
            });
        }
        if fold.wins > fold.trades {
            return Err(OosAggregateError5::WinsExceedTrades {
                fold_index: fold.fold_index,
            });
        }
        trades = trades
            .checked_add(fold.trades)
            .ok_or(OosAggregateError5::Overflow {
                fold_index: fold.fold_index,
            })?;
        wins = wins
            .checked_add(fold.wins)
            .ok_or(OosAggregateError5::Overflow {
                fold_index: fold.fold_index,
            })?;
        if !ruined {
            multiplier *= 1.0 + fold.net_return;
            if !multiplier.is_finite() {
                return Err(OosAggregateError5::Overflow {
                    fold_index: fold.fold_index,
                });
            }
            ruined = multiplier <= 0.0;
            if ruined {
                multiplier = 0.0;
            }
        }
        return_sum += fold.net_return;
        best = best.max(fold.net_return);
        worst = worst.min(fold.net_return);
        if fold.net_return > 0.0 {
            positive += 1;
        } else if fold.net_return < 0.0 {
            negative += 1;
        } else {
            flat += 1;
        }
    }
    Ok(OosAggregate5 {
        folds: folds.len(),
        compounded_return: multiplier - 1.0,
        equity_multiplier: multiplier,
        mean_fold_return: return_sum / folds.len() as f64,
        best_fold_return: best,
        worst_fold_return: worst,
        total_trades: trades,
        total_wins: wins,
        total_non_wins: trades - wins,
        positive_folds: positive,
        negative_folds: negative,
        flat_folds: flat,
        ruined,
    })
}

/// One named strategy's aggregate, for side-by-side comparison.
#[derive(Debug, Clone, PartialEq)]
pub struct NamedOosAggregate5 {
    /// Caller-supplied label, e.g. `"rsi"` or `"buy_and_hold"`.
    pub name: String,
    /// That strategy's OOS aggregate.
    pub aggregate: OosAggregate5,
}

/// Aggregates several named strategies, preserving the input order.
/// The first invalid strategy aborts the call; partial comparisons
/// are never returned, so a table cannot silently drop a strategy.
pub fn aggregate_named_oos5(
    strategies: &[(String, Vec<OosFoldOutcome5>)],
) -> Result<Vec<NamedOosAggregate5>, OosAggregateError5> {
    let mut out = Vec::with_capacity(strategies.len());
    for (name, folds) in strategies {
        out.push(NamedOosAggregate5 {
            name: name.clone(),
            aggregate: aggregate_oos5(folds)?,
        });
    }
    Ok(out)
}

/// Names of strategies passing the gate, in input order. An empty
/// result (nothing passed) is a valid, reportable outcome.
pub fn passing_strategies5(named: &[NamedOosAggregate5]) -> Vec<&str> {
    named
        .iter()
        .filter(|entry| entry.aggregate.passes_gate())
        .map(|entry| entry.name.as_str())
        .collect()
}

/// One-line measured summary; wording never claims profitability.
pub fn oos_aggregate_summary5(name: &str, aggregate: &OosAggregate5) -> String {
    let win_rate = aggregate
        .win_rate()
        .map_or_else(|| "n/a".to_string(), |rate| format!("{:.1}%", rate * 100.0));
    format!(
        "{name}: folds={} compounded_oos={:.2}% trades={} wins={} \
         win_rate={win_rate} positive_folds={}/{} gate={}",
        aggregate.folds,
        aggregate.compounded_return * 100.0,
        aggregate.total_trades,
        aggregate.total_wins,
        aggregate.positive_folds,
        aggregate.folds,
        if aggregate.passes_gate() {
            "PASS_POSITIVE_OOS"
        } else {
            "FAIL_NON_POSITIVE_OOS"
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(actual: f64, expected: f64) -> bool {
        (actual - expected).abs() < 1e-9
    }

    fn fold(index: usize, net_return: f64, trades: u64, wins: u64) -> OosFoldOutcome5 {
        OosFoldOutcome5::new(index, net_return, trades, wins)
    }

    #[test]
    fn compounds_folds_and_totals_trades_wins_and_signs() {
        let folds = [
            fold(0, 0.10, 4, 3),
            fold(1, -0.05, 2, 0),
            fold(2, 0.0, 0, 0),
            fold(3, 0.02, 5, 2),
        ];
        let agg = aggregate_oos5(&folds).expect("valid folds");
        assert!(close(agg.compounded_return, 1.10 * 0.95 * 1.02 - 1.0));
        assert!(close(agg.equity_multiplier, 1.0659));
        assert!(close(agg.mean_fold_return, 0.07 / 4.0));
        assert!(close(agg.best_fold_return, 0.10));
        assert!(close(agg.worst_fold_return, -0.05));
        assert_eq!(agg.folds, 4);
        assert_eq!(agg.total_trades, 11);
        assert_eq!(agg.total_wins, 5);
        assert_eq!(agg.total_non_wins, 6);
        assert_eq!(agg.positive_folds, 2);
        assert_eq!(agg.negative_folds, 1);
        assert_eq!(agg.flat_folds, 1);
        assert!(close(agg.positive_fold_fraction(), 0.5));
        assert!(close(agg.trades_per_fold(), 2.75));
        assert!(close(agg.win_rate().expect("trades exist"), 5.0 / 11.0));
        assert!(agg.passes_gate() && !agg.ruined);
    }

    #[test]
    fn negative_aggregate_fails_gate_and_stays_negative() {
        // More positive folds than negative, yet compounding loses:
        // fold-count majority must not override the gate.
        let folds = [
            fold(0, 0.03, 3, 2),
            fold(1, 0.02, 2, 1),
            fold(2, -0.10, 4, 1),
        ];
        let agg = aggregate_oos5(&folds).expect("valid folds");
        assert!(agg.compounded_return < 0.0);
        assert!(!agg.passes_gate());
        assert_eq!(agg.positive_folds, 2);
        assert_eq!(agg.negative_folds, 1);
        let line = oos_aggregate_summary5("ma", &agg);
        assert!(line.contains("compounded_oos=-5.45%"));
        assert!(line.contains("gate=FAIL_NON_POSITIVE_OOS"));
        assert!(line.contains("positive_folds=2/3"));
    }

    #[test]
    fn flat_tradeless_strategy_has_no_win_rate_and_fails_gate() {
        let folds = [fold(0, 0.0, 0, 0), fold(1, 0.0, 0, 0)];
        let agg = aggregate_oos5(&folds).expect("valid folds");
        assert!(close(agg.compounded_return, 0.0));
        assert!(!agg.passes_gate());
        assert_eq!(agg.win_rate(), None);
        assert_eq!(agg.flat_folds, 2);
        assert!(oos_aggregate_summary5("rsi", &agg).contains("win_rate=n/a"));
    }

    #[test]
    fn ruin_pins_multiplier_but_counts_every_fold() {
        let folds = [
            fold(0, 0.50, 2, 2),
            fold(1, -1.0, 3, 0),
            fold(2, 0.25, 4, 3),
        ];
        let agg = aggregate_oos5(&folds).expect("valid folds");
        assert!(agg.ruined);
        assert!(close(agg.equity_multiplier, 0.0));
        assert!(close(agg.compounded_return, -1.0));
        assert!(!agg.passes_gate());
        assert_eq!(agg.total_trades, 9);
        assert_eq!(agg.total_wins, 5);
        assert_eq!(agg.positive_folds, 2);
        assert_eq!(agg.negative_folds, 1);
    }

    #[test]
    fn from_trade_returns_compounds_and_counts_wins() {
        let outcome =
            OosFoldOutcome5::from_trade_returns(7, &[0.10, -0.05, 0.0, 0.02]).expect("valid");
        assert_eq!(outcome.fold_index, 7);
        assert!(close(outcome.net_return, 1.10 * 0.95 * 1.02 - 1.0));
        assert_eq!(outcome.trades, 4);
        assert_eq!(outcome.wins, 2);
        assert!(outcome.is_positive());
        let empty = OosFoldOutcome5::from_trade_returns(0, &[]).expect("valid");
        assert!(close(empty.net_return, 0.0) && empty.trades == 0 && empty.wins == 0);
        assert_eq!(OosFoldOutcome5::from_trade_returns(0, &[f64::NAN]), None);
        assert_eq!(OosFoldOutcome5::from_trade_returns(0, &[-1.5]), None);
    }

    #[test]
    fn named_aggregation_and_passing_list_preserve_order() {
        let strategies = vec![
            ("ma".to_string(), vec![fold(0, -0.02, 3, 1)]),
            (
                "rsi".to_string(),
                vec![fold(0, 0.04, 2, 1), fold(1, -0.01, 2, 1)],
            ),
            ("buy_and_hold".to_string(), vec![fold(0, 0.01, 1, 1)]),
        ];
        let named = aggregate_named_oos5(&strategies).expect("valid strategies");
        assert_eq!(named.len(), 3);
        assert_eq!(named[0].name, "ma");
        assert!(close(named[1].aggregate.compounded_return, 0.0296));
        assert_eq!(passing_strategies5(&named), vec!["rsi", "buy_and_hold"]);
        let none_pass = aggregate_named_oos5(&strategies[..1]).expect("valid");
        assert!(passing_strategies5(&none_pass).is_empty());
    }

    #[test]
    fn invalid_inputs_are_rejected() {
        assert_eq!(aggregate_oos5(&[]), Err(OosAggregateError5::Empty));
        let dup = [fold(1, 0.01, 1, 1), fold(1, 0.01, 1, 1)];
        assert_eq!(
            aggregate_oos5(&dup),
            Err(OosAggregateError5::OutOfOrderFold { fold_index: 1 })
        );
        let backwards = [fold(2, 0.01, 1, 1), fold(0, 0.01, 1, 1)];
        assert_eq!(
            aggregate_oos5(&backwards),
            Err(OosAggregateError5::OutOfOrderFold { fold_index: 0 })
        );
        assert_eq!(
            aggregate_oos5(&[fold(0, f64::INFINITY, 0, 0)]),
            Err(OosAggregateError5::NonFiniteReturn { fold_index: 0 })
        );
        assert_eq!(
            aggregate_oos5(&[fold(3, -1.01, 1, 0)]),
            Err(OosAggregateError5::ReturnBelowMinusOne { fold_index: 3 })
        );
        assert_eq!(
            aggregate_oos5(&[fold(0, 0.01, 2, 3)]),
            Err(OosAggregateError5::WinsExceedTrades { fold_index: 0 })
        );
        let huge = [fold(0, 1e308, 0, 0), fold(1, 1e308, 0, 0)];
        assert_eq!(
            aggregate_oos5(&huge),
            Err(OosAggregateError5::Overflow { fold_index: 1 })
        );
    }
}
