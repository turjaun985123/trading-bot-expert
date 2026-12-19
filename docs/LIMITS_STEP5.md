# Step 5 Limits — What This Build Cannot Do

Trading Bot Expert Step 5 adds strategy depth: three strategy families
(moving-average crossover, RSI mean-reversion, and RSI with a regime
filter) compared against a buy-and-hold benchmark by walk-forward
validation on recorded BTCUSDT 15-minute candles. This document states
the limits of that work plainly, so no reader — including a future
contributor — mistakes a comparison report for a trading system, or a
measured historical result for a promise about the future.

Nothing in Step 5 is a profit claim, an accuracy claim, or a
recommendation to trade. A strategy passes the Step 5 gate only if its
out-of-sample compounded return is positive after costs, and a negative
result is reported as negative. Whether any strategy passed is a
measured fact recorded elsewhere (see "Measured result, stated
honestly" below); this document makes no claim either way.

## Hard limits: no orders, no keys, no live trading

- **No orders.** No code path in Step 5 places, modifies, or cancels an
  order. The strategy comparison is an offline computation over
  recorded candles; it produces reports, not trades. Adding more
  strategy families does not change this — a signal in a backtest is
  not an order, and no signal in this build can reach an exchange.
- **No API keys.** Step 5 needs no credentials and accepts none. There
  is no key storage, no signing of private requests, and no account
  access. Do not add keys to config files, environment variables, or
  the repository "for later" — a later step that needs keys must design
  their handling explicitly and get its own approval.
- **Testnet-only execution boundary.** Where execution concepts exist
  at all in this project, they are confined to the Binance Spot
  testnet. Live endpoints are refused by design, and Step 5 does not
  weaken that refusal.
- **No paper trading yet.** Step 5 does not run against a live or
  testnet price stream, does not simulate an account balance in real
  time, and does not prove any strategy would behave the same way when
  fed bars one at a time as they close. That is a later, separately
  approved step.
- **No money at risk, and no protection for money.** Because nothing
  trades, Step 5 cannot lose funds — but it also contains no tested
  risk engine, position sizing, kill switch, or drawdown halt that has
  ever acted on a real or simulated account. The RSI strategies'
  300 bps stop-loss and 96-bar maximum hold are backtest exit rules,
  not a risk control that will fire in the future. Backtest statistics
  such as maximum drawdown describe the past; they are not a control.

## One symbol, one year, one timeframe

- **One symbol.** All Step 5 results are for BTCUSDT only. Nothing here
  says anything about other pairs, other venues, or other asset
  classes. A strategy that looks acceptable on BTCUSDT may fail
  immediately on a thinner, more volatile, or differently structured
  market, and Step 5 contains no evidence either way.
- **One year.** The recorded dataset covers 2025-12-01 to 2026-11-30
  (35,040 candles) from the Binance public archive, checksum-verified.
  One year is one sample of market regimes: whatever trends, ranges,
  crashes, and recoveries happened to occur in that window are
  over-represented, and regimes that did not occur are untested. The
  walk-forward design (train 30 days, test 7 days, step 7 days,
  47 folds) measures out-of-sample behaviour *within* that year; it
  cannot measure behaviour in a different year.
- **One timeframe.** All candles are 15-minute. Results do not transfer
  to other bar sizes: signal frequency, cost drag per trade, and the
  meaning of parameters such as a 96-bar maximum hold all change with
  the timeframe.
- **One venue's data.** Candles come from a single exchange's public
  archive. Prices, gaps, and microstructure on other venues differ,
  and the archive itself is taken as recorded — checksum verification
  proves the files are the ones the archive published, not that the
  underlying market data is free of exchange-side errors.

## Long-only, closed-bar, next-open: the simulation's shape

- **Long-only.** Every strategy in Step 5 can only be long or flat.
  There is no shorting, no leverage, no margin, and no funding-rate or
  borrow-cost modelling. In a falling market the best any of these
  strategies can do is sit in cash; comparisons against buy-and-hold
  must be read with that asymmetry in mind.
- **Closed-bar signals, next-open fills.** Signals are computed on
  closed bars and filled at the next bar's open. This avoids the
  look-ahead error of trading on a bar's close with knowledge of that
  close, but it is still an idealisation: a real order sent after a
  bar closes fills at whatever price is available when it reaches the
  book, which is not guaranteed to be the next open.
- **No partial fills, no queue, no book.** The simulation assumes every
  signal fills completely at the modelled price. There is no order
  book, no depth, no spread dynamics beyond the flat cost model below,
  and no rejection, latency, or downtime. Position size never affects
  the fill price, which is false at any meaningful size.
- **No account constraints.** There is no minimum order size, no lot
  rounding, no balance or margin check, and no handling of exchange
  maintenance windows, symbol halts, or delistings. The simulated
  account is an abstract compounding number, not an account.

## The costs model is a flat approximation

- **Default costs.** The default model charges fees of 10 bps plus
  slippage of 5 bps per side, applied uniformly to every fill.
- **Sensitivity, not truth.** Costs are also evaluated at total levels
  of 0, 5, 10, 15, and 20 bps so a reader can see how sensitive each
  strategy is to the assumption. The 0 bps column is a diagnostic
  upper bound, never an achievable result.
- **What flat bps cannot express.** Real costs vary with volatility,
  time of day, order size, and venue fee tier; spreads widen exactly
  when strategies most want to trade. A flat per-side charge cannot
  capture that, and a strategy that only survives at low assumed costs
  should be treated as not surviving.
- **Costs not modelled at all.** Taxes, withdrawal and transfer fees,
  funding, borrow costs, and the cost of idle cash are all absent.
  None of the reported returns are net of anything except the modelled
  fees and slippage.

## Strategy and selection limits

- **Small, hand-chosen grids.** The MA crossover grid is 15 pairs
  (fast in [5, 9, 12, 21], slow in [21, 30, 50, 100], fast < slow).
  RSI mean-reversion is 12 combinations (Wilder RSI period in [7, 14],
  buy on a cross below [25, 30, 35], exit at RSI >= [50, 60], a 300 bps
  stop-loss, or a 96-bar maximum hold). RSI plus regime filter is the
  same 12 crossed with three regime gates (EMA200 slope up over
  96 bars, ADX14 < 25 ranging, ATR14/close <= 0.004 volatility gate),
  36 combinations. These grids are small enough to limit overfitting
  pressure, but they are still choices: a different grid is a different
  experiment, and the best cell of a grid is not evidence the grid was
  the right one.
- **Selection on train only.** Parameters are selected on each fold's
  training window and evaluated on the following test window. That is
  the correct discipline, but with 47 folds and up to 36 combinations,
  selection noise remains: the chosen parameters can be the luckiest on
  train rather than the best in any durable sense, and neighbouring
  folds may choose very different parameters.
- **More strategies, more chances to fool ourselves.** Comparing three
  families plus a benchmark multiplies the number of ways a positive
  out-of-sample number can arise by chance. The pass gate (positive
  out-of-sample compounded return after costs) is a minimum bar, not
  proof of an edge; a strategy that barely clears it on one symbol and
  one year has cleared very little.
- **Regime filters are hypotheses, not facts.** The EMA200-slope,
  ADX, and ATR gates encode guesses about when RSI mean-reversion
  should be allowed to trade. Step 5 tests those guesses on the same
  single year; it does not establish that the regimes are real,
  stable, or detectable in advance outside this dataset.
- **Buy-and-hold is a benchmark, not a recommendation.** The per-fold
  buy-and-hold comparison exists to expose whether a strategy added
  anything over simply holding. Beating it in a falling market by
  sitting in cash, or lagging it in a rising market, are both
  unsurprising for long-only strategies and neither is, by itself, a
  verdict on quality.

## Measured result, stated honestly

The measured Step 5 numbers belong to the coordinator's results
documents, not to this limits document. Where a measured number would
belong here, the placeholder stands until the coordinator fills it:

- MA crossover, out-of-sample compounded return after default costs:
  measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md
- RSI mean-reversion, out-of-sample compounded return after default
  costs: measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md
- RSI plus regime filter, out-of-sample compounded return after
  default costs: measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md
- Buy-and-hold benchmark over the same folds: measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md
- Pass/fail against the Step 5 gate for each strategy:
  measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md

Whatever those numbers are, they describe one symbol, one year, one
timeframe, long-only, under a flat costs model, with no orders placed.
A positive number would not be a profit claim, an accuracy claim, or a
reason to trade; a negative number is reported as negative and is a
valid, useful result of the experiment.

## What Step 5 does not prove

- It does not prove any strategy has an edge, will be profitable, or
  will behave similarly on future data, other symbols, or other
  timeframes.
- It does not prove the simulation matches live execution; no order
  has ever been placed, on testnet or anywhere else, by this code.
- It does not prove the parameters selected per fold are stable,
  meaningful, or preferable to any parameters outside the grids.
- It does not prove the costs model is adequate for any real account,
  size, or venue.
- It does not move the project closer to live trading by itself. Any
  step toward paper trading, testnet orders, API keys, or live
  endpoints requires its own explicit approval and its own limits
  document.
