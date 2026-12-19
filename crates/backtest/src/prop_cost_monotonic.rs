//! Property checks: higher trading cost never improves a fixed-parameter run.
//!
//! The property under test is deliberately narrow. The trade list is fixed
//! first (same entries, same exits, same fill prices, as produced by one
//! parameter set on one data slice); only the per-side cost in basis points
//! varies. Under those conditions final equity must be monotonically
//! non-increasing in cost: charging more per side can leave equity unchanged
//! (no trades, or equal costs) but can never raise it.
//!
//! This says nothing about profitability. A run can lose money at every cost
//! level, and usually does once costs are realistic; the property only pins
//! down the direction of the cost effect so a sign error in fee or slippage
//! handling cannot silently flatter a strategy. It also does not cover
//! cost-dependent behaviour (for example a strategy that trades less when
//! costs rise): if the trade list changes with cost, monotonicity is not
//! guaranteed by this module and must be argued separately.
//!
//! Cost model: long-only round trips. Buying pays `entry * (1 + c)` and
//! selling receives `exit * (1 - c)`, where `c = bps / 10_000` is the total
//! per-side cost (fees plus slippage). Each trade therefore multiplies
//! equity by `(exit / entry) * (1 - c) / (1 + c)`, which is strictly
//! decreasing in `c` whenever at least one trade exists.

/// Default per-side cost sensitivity ladder, in basis points.
///
/// Matches the Step 5 sensitivity sweep (0/5/10/15/20 bps per side, where
/// the default run charges 10 bps fees plus 5 bps slippage per side).
pub const DEFAULT_LADDER_BPS: [f64; 5] = [0.0, 5.0, 10.0, 15.0, 20.0];

/// Tolerance used when comparing equities for monotonicity.
///
/// Equities are products of many factors, so exact float comparison would
/// flag harmless rounding as a violation. The tolerance is relative to the
/// larger equity magnitude, with an absolute floor of this value.
pub const MONOTONIC_EPSILON: f64 = 1e-9;

/// One completed long round trip at fixed fill prices.
///
/// Prices are the already-decided fill prices (for example next-open fills
/// after a closed-bar signal). Costs are applied on top by this module, so
/// the same `TradeSpan` list can be repriced at any cost level.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TradeSpan {
    /// Fill price paid on entry, before costs. Must be finite and positive.
    pub entry_price: f64,
    /// Fill price received on exit, before costs. Must be finite and positive.
    pub exit_price: f64,
}

impl TradeSpan {
    /// Creates a trade span, rejecting non-finite or non-positive prices.
    pub fn new(entry_price: f64, exit_price: f64) -> Option<Self> {
        if is_positive_finite(entry_price) && is_positive_finite(exit_price) {
            Some(Self {
                entry_price,
                exit_price,
            })
        } else {
            None
        }
    }

    /// Gross price ratio `exit / entry`, before any costs.
    pub fn gross_factor(&self) -> f64 {
        self.exit_price / self.entry_price
    }
}

/// Result of repricing one fixed trade list across a cost ladder.
#[derive(Debug, Clone, PartialEq)]
pub struct MonotonicReport {
    /// Cost levels checked, in basis points per side, ascending.
    pub costs_bps: Vec<f64>,
    /// Final equity at each cost level, aligned with `costs_bps`.
    pub equities: Vec<f64>,
    /// True when every step is non-increasing within tolerance.
    pub monotonic: bool,
    /// Largest equity increase between adjacent ladder steps.
    ///
    /// Zero (or negative) when the property holds; a positive value beyond
    /// tolerance is the size of the worst violation.
    pub worst_increase: f64,
}

fn is_positive_finite(value: f64) -> bool {
    value.is_finite() && value > 0.0
}

fn valid_cost_bps(cost_bps: f64) -> bool {
    // A per-side cost of 10_000 bps (100%) or more would make the sell
    // proceeds zero or negative, which is outside the model.
    cost_bps.is_finite() && (0.0..10_000.0).contains(&cost_bps)
}

fn valid_trades(trades: &[TradeSpan]) -> bool {
    trades
        .iter()
        .all(|t| is_positive_finite(t.entry_price) && is_positive_finite(t.exit_price))
}

/// Net equity multiplier of one trade at `cost_bps` per side.
///
/// Returns `None` for an invalid trade or cost. At zero cost this is the
/// gross factor; for any positive cost it is strictly smaller.
pub fn net_factor(trade: &TradeSpan, cost_bps: f64) -> Option<f64> {
    if !valid_cost_bps(cost_bps)
        || !is_positive_finite(trade.entry_price)
        || !is_positive_finite(trade.exit_price)
    {
        return None;
    }
    let c = cost_bps / 10_000.0;
    Some(trade.gross_factor() * (1.0 - c) / (1.0 + c))
}

/// Final equity from compounding `trades` starting at `initial_equity`.
///
/// Trades are applied sequentially at full equity (no leverage, no partial
/// sizing), matching a long-only all-in/all-out backtest. An empty trade
/// list returns `initial_equity` unchanged at every cost level. Returns
/// `None` if the initial equity, any trade, or the cost is invalid.
pub fn final_equity(initial_equity: f64, trades: &[TradeSpan], cost_bps: f64) -> Option<f64> {
    if !is_positive_finite(initial_equity) || !valid_cost_bps(cost_bps) || !valid_trades(trades) {
        return None;
    }
    let mut equity = initial_equity;
    for trade in trades {
        equity *= net_factor(trade, cost_bps)?;
    }
    Some(equity)
}

/// Total return (final / initial - 1) of a fixed trade list at a cost level.
///
/// Returns `None` on the same invalid inputs as [`final_equity`]. The sign
/// is whatever the trades produce; this module never asserts it is positive.
pub fn total_return(initial_equity: f64, trades: &[TradeSpan], cost_bps: f64) -> Option<f64> {
    let equity = final_equity(initial_equity, trades, cost_bps)?;
    Some(equity / initial_equity - 1.0)
}

/// Equity lost by moving from `low_bps` to `high_bps` per side.
///
/// For a fixed trade list with `high_bps >= low_bps` this is always
/// non-negative (zero only when there are no trades or the costs are
/// equal). Returns `None` on invalid inputs.
pub fn cost_drag(
    initial_equity: f64,
    trades: &[TradeSpan],
    low_bps: f64,
    high_bps: f64,
) -> Option<f64> {
    let low = final_equity(initial_equity, trades, low_bps)?;
    let high = final_equity(initial_equity, trades, high_bps)?;
    Some(low - high)
}

/// Checks the monotonicity property across an ascending cost ladder.
///
/// `costs_bps` must be non-empty, valid, and sorted ascending; otherwise
/// `None` is returned rather than silently reordering, so a caller bug in
/// ladder construction surfaces instead of being masked. Adjacent equities
/// may increase by at most a relative [`MONOTONIC_EPSILON`] before the step
/// counts as a violation.
pub fn check_cost_ladder(
    initial_equity: f64,
    trades: &[TradeSpan],
    costs_bps: &[f64],
) -> Option<MonotonicReport> {
    if costs_bps.is_empty() || !costs_bps.iter().all(|&c| valid_cost_bps(c)) {
        return None;
    }
    if costs_bps.windows(2).any(|pair| pair[1] < pair[0]) {
        return None;
    }
    let mut equities = Vec::with_capacity(costs_bps.len());
    for &cost in costs_bps {
        equities.push(final_equity(initial_equity, trades, cost)?);
    }
    let mut worst_increase = f64::NEG_INFINITY;
    let mut monotonic = true;
    for pair in equities.windows(2) {
        let increase = pair[1] - pair[0];
        if increase > worst_increase {
            worst_increase = increase;
        }
        let tolerance = MONOTONIC_EPSILON * pair[0].abs().max(1.0);
        if increase > tolerance {
            monotonic = false;
        }
    }
    if equities.len() < 2 {
        worst_increase = 0.0;
    }
    Some(MonotonicReport {
        costs_bps: costs_bps.to_vec(),
        equities,
        monotonic,
        worst_increase,
    })
}

/// Convenience predicate: does the property hold on the default ladder?
///
/// Uses [`DEFAULT_LADDER_BPS`]. Returns `false` on invalid inputs, since a
/// run that cannot be priced cannot be shown to satisfy the property.
pub fn holds_on_default_ladder(initial_equity: f64, trades: &[TradeSpan]) -> bool {
    check_cost_ladder(initial_equity, trades, &DEFAULT_LADDER_BPS)
        .is_some_and(|report| report.monotonic)
}

/// Builds fixed trade spans from a per-bar long/flat position series.
///
/// Entry fill is the price of the first long bar of each run; exit fill is
/// the price of the first flat bar after the run, or the last price if the
/// position is still open at the end of the series. This mirrors a
/// closed-bar signal filled at the next bar, with `prices` holding the fill
/// price of each bar. Returns `None` on length mismatch or invalid prices.
pub fn trades_from_positions(prices: &[f64], long: &[bool]) -> Option<Vec<TradeSpan>> {
    if prices.len() != long.len() || !prices.iter().all(|&p| is_positive_finite(p)) {
        return None;
    }
    let mut trades = Vec::new();
    let mut entry: Option<f64> = None;
    for (&price, &is_long) in prices.iter().zip(long.iter()) {
        match (entry, is_long) {
            (None, true) => entry = Some(price),
            (Some(entry_price), false) => {
                trades.push(TradeSpan {
                    entry_price,
                    exit_price: price,
                });
                entry = None;
            }
            _ => {}
        }
    }
    if let (Some(entry_price), Some(&last_price)) = (entry, prices.last()) {
        trades.push(TradeSpan {
            entry_price,
            exit_price: last_price,
        });
    }
    Some(trades)
}

/// Deterministic synthetic trade list for property testing.
///
/// Uses a small linear congruential generator so tests need no external
/// crates and reproduce exactly. Prices wander around 100.0; the resulting
/// trades are a mix of winners and losers and carry no market meaning.
pub fn synthetic_trades(seed: u64, count: usize) -> Vec<TradeSpan> {
    let mut state = seed.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut next_unit = move || {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        // Top 53 bits mapped into [0, 1).
        (state >> 11) as f64 / (1u64 << 53) as f64
    };
    let mut trades = Vec::with_capacity(count);
    let mut price = 100.0;
    for _ in 0..count {
        let entry_price = price;
        // Per-trade move in roughly [-4%, +4%].
        let drift = (next_unit() - 0.5) * 0.08;
        price = (price * (1.0 + drift)).max(1.0);
        trades.push(TradeSpan {
            entry_price,
            exit_price: price,
        });
    }
    trades
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approx_eq(a: f64, b: f64) -> bool {
        (a - b).abs() <= 1e-9 * a.abs().max(b.abs()).max(1.0)
    }

    fn sample_trades() -> Vec<TradeSpan> {
        vec![
            TradeSpan::new(100.0, 110.0).unwrap(),
            TradeSpan::new(110.0, 99.0).unwrap(),
            TradeSpan::new(99.0, 118.8).unwrap(),
        ]
    }

    #[test]
    fn zero_cost_matches_gross_compounding() {
        let trades = sample_trades();
        let equity = final_equity(1_000.0, &trades, 0.0).unwrap();
        // 1.10 * 0.90 * 1.20 = 1.188 gross.
        assert!(approx_eq(equity, 1_188.0));
        assert!(approx_eq(
            total_return(1_000.0, &trades, 0.0).unwrap(),
            0.188
        ));
    }

    #[test]
    fn default_ladder_is_monotonic_for_mixed_trades() {
        let trades = sample_trades();
        let report = check_cost_ladder(1_000.0, &trades, &DEFAULT_LADDER_BPS).unwrap();
        assert!(report.monotonic);
        assert!(report.worst_increase <= 0.0);
        assert_eq!(report.equities.len(), DEFAULT_LADDER_BPS.len());
        // With trades present, each higher cost is strictly worse.
        for pair in report.equities.windows(2) {
            assert!(pair[1] < pair[0]);
        }
        assert!(holds_on_default_ladder(1_000.0, &trades));
    }

    #[test]
    fn higher_cost_worsens_a_losing_run_too() {
        // Monotonicity is about direction, not profit: a losing fixed run
        // must lose at least as much when costs rise.
        let trades = vec![
            TradeSpan::new(100.0, 90.0).unwrap(),
            TradeSpan::new(90.0, 81.0).unwrap(),
        ];
        let free = final_equity(1_000.0, &trades, 0.0).unwrap();
        let costly = final_equity(1_000.0, &trades, 20.0).unwrap();
        assert!(free < 1_000.0);
        assert!(costly < free);
        assert!(holds_on_default_ladder(1_000.0, &trades));
    }

    #[test]
    fn no_trades_means_costs_change_nothing() {
        let report = check_cost_ladder(500.0, &[], &DEFAULT_LADDER_BPS).unwrap();
        assert!(report.monotonic);
        assert!(report.equities.iter().all(|&e| approx_eq(e, 500.0)));
        assert!(approx_eq(cost_drag(500.0, &[], 0.0, 20.0).unwrap(), 0.0));
    }

    #[test]
    fn equal_costs_give_equal_equity_and_drag_is_nonnegative() {
        let trades = sample_trades();
        let a = final_equity(1_000.0, &trades, 15.0).unwrap();
        let b = final_equity(1_000.0, &trades, 15.0).unwrap();
        assert!(approx_eq(a, b));
        for &low in &DEFAULT_LADDER_BPS {
            for &high in &DEFAULT_LADDER_BPS {
                if high >= low {
                    let drag = cost_drag(1_000.0, &trades, low, high).unwrap();
                    assert!(drag >= -1e-9, "drag {drag} for {low} -> {high}");
                }
            }
        }
    }

    #[test]
    fn property_holds_across_many_synthetic_runs() {
        for seed in 0..64u64 {
            let trades = synthetic_trades(seed, 40);
            let report = check_cost_ladder(10_000.0, &trades, &DEFAULT_LADDER_BPS).unwrap();
            assert!(report.monotonic, "seed {seed} violated monotonicity");
            assert!(report.worst_increase <= 0.0, "seed {seed}");
            // A finer ladder must satisfy the property as well.
            let fine: Vec<f64> = (0..=40).map(|i| f64::from(i) * 0.5).collect();
            let fine_report = check_cost_ladder(10_000.0, &trades, &fine).unwrap();
            assert!(fine_report.monotonic, "seed {seed} fine ladder");
        }
    }

    #[test]
    fn net_factor_shrinks_with_cost_for_single_trade() {
        let trade = TradeSpan::new(50.0, 55.0).unwrap();
        let mut previous = net_factor(&trade, 0.0).unwrap();
        assert!(approx_eq(previous, 1.1));
        for &cost in &[1.0, 5.0, 15.0, 50.0, 200.0] {
            let factor = net_factor(&trade, cost).unwrap();
            assert!(factor < previous, "cost {cost}");
            previous = factor;
        }
    }

    #[test]
    fn positions_convert_to_fixed_trades_then_obey_property() {
        let prices = [100.0, 101.0, 102.0, 103.0, 104.0, 105.0];
        let long = [false, true, true, false, true, true];
        let trades = trades_from_positions(&prices, &long).unwrap();
        assert_eq!(trades.len(), 2);
        assert!(approx_eq(trades[0].entry_price, 101.0));
        assert!(approx_eq(trades[0].exit_price, 103.0));
        // Still long at the end: exit at the last price.
        assert!(approx_eq(trades[1].entry_price, 104.0));
        assert!(approx_eq(trades[1].exit_price, 105.0));
        assert!(holds_on_default_ladder(1_000.0, &trades));
        assert!(trades_from_positions(&prices, &long[..3]).is_none());
    }

    #[test]
    fn invalid_inputs_are_rejected() {
        let trades = sample_trades();
        assert!(final_equity(0.0, &trades, 5.0).is_none());
        assert!(final_equity(-100.0, &trades, 5.0).is_none());
        assert!(final_equity(1_000.0, &trades, -1.0).is_none());
        assert!(final_equity(1_000.0, &trades, 10_000.0).is_none());
        assert!(final_equity(1_000.0, &trades, f64::NAN).is_none());
        assert!(TradeSpan::new(0.0, 100.0).is_none());
        assert!(TradeSpan::new(100.0, f64::INFINITY).is_none());
        // Unsorted or empty ladders are caller bugs, not silently fixed.
        assert!(check_cost_ladder(1_000.0, &trades, &[10.0, 5.0]).is_none());
        assert!(check_cost_ladder(1_000.0, &trades, &[]).is_none());
        assert!(!holds_on_default_ladder(-1.0, &trades));
    }

    #[test]
    fn single_cost_ladder_is_trivially_monotonic() {
        let trades = sample_trades();
        let report = check_cost_ladder(1_000.0, &trades, &[15.0]).unwrap();
        assert!(report.monotonic);
        assert!(approx_eq(report.worst_increase, 0.0));
        assert_eq!(report.equities.len(), 1);
    }
}
