# Backtest Honesty

How backtests in Trading Bot Expert must be run and reported so a result
means what it appears to mean — and no more than that.

Status: Step 2 foundation. The `crates/backtest` crate currently provides
cost and metric helpers (fees, slippage, walk-forward splits, win rate,
expectancy, profit factor, Sharpe, max drawdown, equity curve, trade
stats). A full event-driven replay engine and walk-forward validation are
later steps in `docs/CHARTER.md`. This document sets the rules those steps
must obey; it does not claim they are already built or verified.

## The honest bar

- No backtest result is a profit or accuracy guarantee. Past simulated
  performance does not predict future performance, on testnet or anywhere
  else.
- A number is only claimable as: "measured on this named dataset, over
  this date range, with these cost assumptions, using this code version."
  Anything shorter than that is marketing, not measurement.
- If fees, slippage, or spread were set to zero, the result must say so
  in the same sentence as any return figure. A zero-cost result is a
  debugging aid, never evidence a strategy works.
- Losing and flat results are reported with the same prominence as
  winning ones. Deleting a bad run, a bad symbol, or a bad period from a
  report is falsification, not editing.

## Scope guardrails

These rules come from the owner's Step 2 decision and apply to every
backtest, however it is run:

- Crypto first, Binance Spot **testnet only**. Backtests run on recorded
  or public market data; they place no orders at all.
- **No API keys** are needed for backtesting and none may be added to the
  repo, config examples, fixtures, or reports to run one. A backtest that
  needs a key is designed wrong.
- Live endpoints stay unreachable. Enabling live trading requires a
  future explicit approval step by the owner; a good backtest is not
  that approval and must never be presented as if it were.
- The core stays market-agnostic. Cost models take caller-supplied
  parameters; they do not hard-code one venue's current rates as if they
  were universal or permanent. Venue rates change, and a rate copied
  into code silently becomes a wrong assumption later.

## No look-ahead

Look-ahead is using information at decision time that would not have
been available at that moment in real trading. It is the easiest way to
produce a beautiful, worthless backtest. The rules:

1. **Closed candles only.** A signal computed from a candle may only use
   that candle's data after the candle has closed. Acting on a candle's
   final close, high, or low during the candle itself is look-ahead.
2. **Next-bar fills.** A signal generated at the close of bar *t* fills
   no earlier than bar *t+1* (its open, or a modelled price inside it).
   Filling at the same close that produced the signal assumes you traded
   at a price you only learned after the fact.
3. **Indicator warm-up is not free.** Indicators such as SMA, EMA, RSI,
   MACD, ATR, and Bollinger Bands need a warm-up period. Bars consumed
   by warm-up produce no signals, and the report states how many bars
   were excluded. Seeding an indicator with future data to skip warm-up
   is look-ahead.
4. **No future-derived normalisation.** Scaling, ranking, or selecting
   symbols using statistics computed over the whole dataset (for example
   "the ten most volatile pairs this year") leaks the future into every
   earlier decision. Selection must use only data available at the
   selection date.
5. **Point-in-time data.** If a dataset was revised, restated, or
   backfilled after the fact, that must be disclosed. Symbols that were
   delisted or pairs that stopped trading must not quietly disappear
   from a universe (survivorship bias); if the data source only contains
   survivors, the report says so.
6. **Timestamps are explicit.** Every dataset states its timezone (UTC
   for exchange data), candle open/close convention, and how gaps,
   duplicate bars, and out-of-order bars were handled. A silent timezone
   shift is a silent look-ahead or delay.

A quick self-test for any new feature: "Could a trader sitting at that
timestamp, with only the feed received up to that moment, have computed
exactly this?" If not, it does not go in.

## Fees

Fees are charged on **both** legs of a round trip, and they compound
against high-turnover strategies. Modelling rules:

- State maker and taker rates separately, in basis points (1 bp =
  0.01%), and state which one each simulated fill is assumed to pay.
  Assuming maker rates for market-order-style fills is optimism, not a
  modelling choice; if fill type is uncertain, assume taker.
- Apply the fee to trade notional on entry and on exit, in the quote
  currency, including any minimum/maximum fee bounds the venue imposes.
  The helpers in `crates/backtest` (`FeeSchedule`, `Fill`, `FeeLedger`)
  exist for exactly this accounting; reports should show total fees paid
  as its own line, not bury it inside net P&L.
- Discounts (for example paying fees in a venue token, or volume tiers)
  are only modelled if the account would actually qualify, and the
  report names the assumption. Default is no discount.
- Break-even move: a round trip at taker rate *f* bps per leg needs a
  favourable move greater than roughly 2*f* bps plus spread and slippage
  before it earns anything. If a strategy's average gross win is near
  that threshold, say so plainly — the edge, if any, is inside the cost
  noise.
- Rates are inputs with a source and a date ("venue schedule as checked
  on YYYY-MM-DD"), never constants presented as facts. When in doubt,
  run the sensitivity check below with higher fees.

## Slippage and spread

Slippage is the adverse difference between the reference price (candle
close, mid price) and the assumed fill price. Buys fill above the
reference, sells below it. Ignoring it makes every backtest
systematically optimistic.

- Every report states its slippage model and parameters: fixed bps,
  fraction of bid/ask spread, volatility-proportional, size-based
  market impact, or a combination. "Default slippage" without numbers
  is not a statement.
- Spread is a real cost even with zero modelled slippage: crossing from
  mid to bid/ask on entry and exit. If the data has no bid/ask (candle
  data usually does not), the spread assumption is an explicit input,
  not an implicit zero.
- Size matters. A fill assumption that is plausible for a small order
  on a liquid pair is not plausible for a large order or a thin pair.
  If order size is a meaningful fraction of bar volume, use a
  size-aware impact model and cap participation; do not assume the
  whole order fills at one price.
- Partial fills, rejected orders, minimum notional/quantity rules, and
  price/quantity precision (tick size, step size) are either modelled
  or listed as unmodelled. Unmodelled is acceptable in early steps;
  unmentioned is not.
- Latency is unmodelled in candle backtests by construction. That is a
  known gap between backtest and any real feed, and reports on
  fast strategies must name it.

## Walk-forward validation

A single backtest over one period, with parameters chosen because they
did well on that period, proves almost nothing: with enough parameter
combinations, some will look good by chance alone. Walk-forward is the
minimum defence.

- Split the series into repeated train (in-sample) and test
  (out-of-sample) windows: fit or select parameters on train, evaluate
  once on the following test window, step forward, repeat. The split
  generator in `crates/backtest` supports rolling windows (fixed train
  length) and anchored windows (train grows from the start); the report
  states which mode, the train/test/step sizes, and the number of
  splits.
- Leave a gap (purge/embargo) between train end and test start when
  features or labels span multiple bars, so overlapping information
  cannot leak across the boundary.
- **Out-of-sample results are the headline.** In-sample results may be
  shown for diagnosis, labelled as in-sample. Parameters must never be
  re-tuned after seeing a test window and then re-reported on the same
  window as if it were still out-of-sample — that converts the test set
  into training data.
- Report every split, including losing ones, plus the aggregate.
  Cherry-picking the best split is the same falsification as deleting a
  bad run.
- Count your trials. If fifty parameter sets were tried and one is
  reported, the report says fifty were tried. The more trials, the
  stronger the evidence must be before the winner means anything.
- A final untouched hold-out period, evaluated once at the end, is
  worth more than another round of tuning. Once it has been looked at
  and acted on, it is no longer a hold-out.

## Metrics and how to read them

Report gross and net side by side, always net of fees, slippage, and
spread. Minimum set for any claimed result:

- Dataset: source, symbol(s), timeframe, date range, bar count, gaps
  and exclusions, warm-up bars dropped.
- Assumptions: maker/taker fees, slippage model and parameters, spread,
  position sizing, starting capital, leverage (none in this foundation;
  if that ever changes it is stated in the headline, not a footnote).
- Trade count. A win rate over 12 trades is an anecdote. State *n*
  wherever a rate or average appears.
- Net return, max drawdown (peak-to-trough, with dates), expectancy per
  trade, profit factor, win rate with average win/loss, total fees
  paid, and turnover.
- Sharpe ratio only with its annualisation basis stated, and with the
  caveat that it assumes roughly normal, independent returns — crypto
  returns are neither. A high Sharpe on a short, calm period is weak
  evidence.
- Equity curve, not just endpoints. Two strategies with the same final
  return and different drawdown paths are different risks.

Red flags that invalidate a result until explained: returns that vanish
when costs double; performance concentrated in one trade, one week, or
one symbol; drawdown far larger than the risk limits in `crates/risk`
would ever permit live; fills at prices outside the bar's high/low
range; trade timestamps that precede their signals.

## Sensitivity checks

Before any result is quoted outside a working note:

1. Re-run with fees and slippage doubled. If the edge disappears, the
   honest summary is "no demonstrated edge after realistic costs."
2. Re-run with fills delayed one extra bar. If performance collapses,
   the strategy was probably harvesting look-ahead or unrealistic
   execution.
3. Re-run on a different period and, where sensible, a different symbol.
   An edge that exists on exactly one pair in exactly one month is a
   description of that month, not a strategy.

## Reproducibility

- A result names the code version (commit), the config/parameters, and
  the dataset identity precisely enough for someone else to re-run it
  and get the same numbers. Randomised elements use a recorded seed.
- Fixtures and replay data committed to the repo are small, named, and
  free of credentials. No API keys, account identifiers, or private
  account data in fixtures or reports — backtesting needs none of them.
- Verification follows the workspace law: GitHub Actions CI is the
  judge for code correctness. A backtest number produced by code that
  has not passed CI on that commit is unverified and must be labelled
  so.

## From backtest to paper — and no further, yet

The charter sequence is backtest, then paper trading on testnet/feed,
then a walk-forward + paper soak, and only then a live-readiness review
with the owner's explicit approval. A backtest, however honest, skips
none of those steps:

- Paper trading tests what a backtest cannot: live feed behaviour,
  order lifecycle, reconnects, and the risk engine and kill switch
  under real timing.
- Testnet fills are not live fills. Testnet liquidity, spreads, and
  counterparty behaviour differ from live markets, so testnet P&L is
  evidence about correctness, not about profitability.
- No result in this project may be described as "accurate",
  "profitable", or "proven" without the dataset, period, costs, and
  out-of-sample status attached. If that sentence feels too long to
  write, the claim is not ready to make.

## Review checklist

For anyone reviewing a backtest report or a change to `crates/backtest`:

- [ ] Signals use closed bars only; fills are next-bar or later.
- [ ] Warm-up bars excluded and counted; no future-derived selection
      or normalisation.
- [ ] Fees on both legs, maker/taker stated, total fees reported.
- [ ] Slippage and spread modelled with named parameters, adverse
      direction on both sides.
- [ ] Walk-forward splits stated; headline numbers out-of-sample; all
      splits and trial count reported.
- [ ] Gross and net shown together; trade count next to every rate.
- [ ] Sensitivity runs (2x costs, +1 bar delay) included or their
      absence explained.
- [ ] Dataset, commit, config, and seed recorded; no keys or account
      data anywhere in the artefacts.
- [ ] No profit/accuracy claim beyond the measured, named result;
      testnet-only / no-live-trading status unchanged.
