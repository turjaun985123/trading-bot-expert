# Step 4 Limits — What This Build Cannot Do

Trading Bot Expert Step 4 adds recorded-data backtesting depth and
walk-forward validation for one strategy (moving-average crossover) on
one symbol (BTCUSDT, 15-minute candles). This document states the
limits of that work plainly, so no reader — including a future
contributor — mistakes a backtest report for a trading system, or a
measured historical result for a promise about the future.

Nothing in Step 4 is a profit claim, an accuracy claim, or a
recommendation to trade. The measured out-of-sample result so far is
negative (see "Measured result, stated honestly" below).

## Hard limits: no orders, no keys, no live trading

- **No orders.** No code path in Step 4 places, modifies, or cancels an
  order. Backtests and walk-forward runs are offline computations over
  recorded candles; they produce reports, not trades.
- **No API keys.** Step 4 needs no credentials and accepts none. There
  is no key storage, no signing of private requests, and no account
  access. Do not add keys to config files, environment variables, or
  the repository "for later" — a later step that needs keys must design
  their handling explicitly and get its own approval.
- **Testnet-only execution boundary.** Where execution concepts exist
  at all in this project, they are confined to the Binance Spot
  testnet. Live endpoints are refused by design, and Step 4 does not
  weaken that refusal.
- **No paper trading yet.** Step 4 does not run against a live or
  testnet price stream, does not simulate an account balance in real
  time, and does not prove the strategy would behave the same way when
  fed bars one at a time as they close. That is a later, separately
  approved step.
- **No money at risk, and no protection for money.** Because nothing
  trades, Step 4 cannot lose funds — but it also contains no tested
  risk engine, position sizing, stop-loss, kill switch, or drawdown
  halt that has ever acted on a real or simulated account. Backtest
  statistics such as maximum drawdown describe the past; they are not
  a control that will fire in the future.

## GUI is a shell, not a product surface

- The GUI in this project is still a model/shell stub. It is not a
  finished desktop application, and Step 4 does not change that.
- There is no real charting surface for inspecting folds, trades, or
  equity curves interactively; results are read from CLI/report
  output.
- There are no GUI controls for starting, stopping, or configuring
  anything that trades — because nothing trades. Any button-like
  element in the shell must not be read as evidence of a working
  control path.
- A real GUI window (the named future step) still needs its own
  design, its own verification, and a human looking at the actual
  rendered result. Green CI does not substitute for that.

## Dataset limits: one symbol, one short period

- **Period.** The recorded dataset is BTCUSDT 15-minute candles from
  September to November 2026: 8,736 candles, roughly 91 days, sourced
  from the public Binance archive (`data.binance.vision`) and committed
  as `data/btcusdt_15m_recorded.csv`.
- **Short.** Ninety-one days is a short sample. It contains whatever
  market regime those three months happened to contain — in this case
  a broadly falling market (see the buy-and-hold figure below) — and
  may contain no sustained uptrend, no sideways range of any length,
  no volatility shock, and no recovery. A strategy that merely loses
  less in a downtrend has not been tested in the conditions where it
  would need to make money.
- **One symbol, one timeframe.** Nothing here says anything about
  other pairs, other timeframes, or other venues. BTCUSDT is among the
  most liquid markets in crypto; results do not transfer to thinner
  markets where spreads and slippage are larger.
- **Few folds.** The walk-forward layout (train 30 days, test 7 days,
  step 7 days) yields only 8 out-of-sample folds from this dataset.
  Eight weekly observations cannot distinguish skill from luck with
  any statistical confidence, and adjacent folds share most of their
  training data, so they are not independent samples.
- **Archive trust.** The data is taken from Binance's public archive
  as recorded. Step 4 does not independently verify the archive
  against a second source, and any error, revision, or gap in the
  archive flows straight into the results. Candle data also hides
  everything inside each 15-minute bar: the path price took, the
  spread at any moment, and the available depth.
- **No survivorship or delisting question — yet.** BTCUSDT existed for
  the whole period, so this dataset cannot reveal how the pipeline
  would handle a delisted, halted, or illiquid symbol. That gap is
  invisible precisely because the chosen symbol is the easy case.

## Strategy and methodology limits

- **One simple strategy.** Long-only MA crossover, with parameters
  selected from a small grid (fast in {5, 9, 12, 21}, slow in
  {21, 30, 50, 100}, fast < slow) on the train window only. No
  shorting, no leverage, no hedging, no volatility targeting, no
  regime filter. "Best" parameters from this grid are best only among
  these few choices, on that train window.
- **Walk-forward reduces overfitting; it does not remove it.** The
  grid, window sizes, step, and selection metric are human choices,
  made with knowledge of how such strategies generally behave. Within
  each fold the test bars are unseen during selection — that is the
  guarantee, and it is the whole guarantee.
- **No look-ahead, within the model.** Signals use closed bars only
  and fills are modelled at the next bar's open. That removes the
  classic same-bar look-ahead error, but it is still a model: a real
  order sent after a bar closes would face latency, spread, and
  partial fills that a next-open fill does not capture.
- **Simplified costs.** The default cost model is a flat 10 bps fee
  plus 5 bps slippage per side, with sensitivity runs at total
  0/5/10/15/20 bps per side. Real costs vary with order size, market
  conditions, fee tier, and whether an order is maker or taker.
  The 0 bps sensitivity row is a diagnostic bound, never an achievable
  assumption.
- **No market-impact or liquidity model.** The backtest assumes every
  modelled fill happens in full at the modelled price, regardless of
  size. That assumption is harmless for a hypothetical small account
  on BTCUSDT and wrong in general.
- **No operational failure modes.** Exchange outages, API errors,
  clock drift, network loss, and process crashes do not exist in a
  backtest. Nothing in Step 4 measures or handles them.

## Measured result, stated honestly

The coordinator's check of the walk-forward run over this dataset
produced approximately:

- 8 out-of-sample folds;
- compounded out-of-sample return of about **-18%** at 15 bps total
  cost per side;
- buy-and-hold over the comparable period of about **-24%**.

Read that correctly:

- The strategy **lost money** out of sample. Losing less than
  buy-and-hold in a falling market is not an edge, not profitability,
  and not evidence the strategy would make money in any other period.
- A long-only strategy that sometimes sits in cash will often lose
  less than buy-and-hold in a downtrend by construction. That
  arithmetic fact explains the gap without needing any predictive
  power.
- These figures come from one short, single-regime sample (see
  above). They should be quoted, if at all, with the period, the
  cost assumption, and the fold count attached — never as a bare
  percentage.
- Sensitivity rows at other cost levels exist to show how fragile or
  robust the number is to the cost assumption, not to let anyone pick
  the most flattering row.

## What Step 4 does not prove

- It does not prove the strategy has positive expectancy.
- It does not prove the parameters selected in any fold are good
  parameters; it only shows they were selected without seeing that
  fold's test bars.
- It does not prove the same code would behave identically on a live
  feed, on testnet, or under real order placement — none of those
  paths exist yet.
- It does not prove anything about other symbols, timeframes,
  regimes, or longer horizons.
- It does not authorise live trading, key handling, or order
  placement. Each of those needs its own explicitly approved step,
  with its own limits document written before, not after, the code.

## What would have to change before stronger claims

- A much longer recorded history spanning multiple regimes (uptrend,
  downtrend, range, volatility shock), and ideally more than one
  symbol, with the same walk-forward discipline.
- Enough out-of-sample folds for the result to mean something
  statistically, reported with dispersion across folds, not only a
  compounded total.
- A cost and fill model checked against observed spreads and, later,
  testnet/paper fills — measured, not assumed.
- A paper-trading step on testnet data, run long enough to compare
  modelled fills against simulated ones bar by bar.
- A real GUI and human review of the actual output, if the project
  is ever to be operated by a person rather than read as reports.

Until those exist, the honest summary of Step 4 is narrow: the
pipeline can replay real recorded data, select parameters without
seeing the test window, charge modelled costs, and report an
out-of-sample result — which, on this short falling-market sample,
was a loss of about 18% against about 24% for buy-and-hold. That is
a measurement. It is not a promise.
