# Backtest Honesty — Step 3

How the Step 3 backtest summary must be read, what it models, what it
deliberately does not model, and why no number it prints is a profit or
accuracy claim.

This is the Step 3 companion to `docs/BACKTEST_HONESTY.md`. That document
sets the general rules for every backtest in this project; this one pins
them to the one gated Step 3 configuration and names its specific limits.
Where the two differ in detail, the stricter reading wins.

## The gated configuration

Step 3 backtests exactly one setup, set by the owner on 2026-12-19:

- **Symbol / timeframe:** `BTCUSDT`, 15m candles.
- **Strategy:** moving-average crossover, fast SMA 9 / slow SMA 21 over
  close prices (periods overridable by flag, but 9/21 is the only gated
  configuration).
- **Venue:** Binance Spot **testnet only** (`testnet.binance.vision`).
  **No API keys, no orders** — the backtest places nothing, on testnet
  or anywhere else, and live endpoints are refused. A backtest result
  is never approval to trade live; that requires a future explicit
  owner step.
- **Direction:** long-only. A bullish cross buys when flat; a bearish
  cross sells when holding. The strategy never shorts, whatever the
  final `LONG`/`SHORT` signal label says about the averages.

Until GitHub Actions CI is green on the exact commit containing this
document and the code it describes, Step 3 is **unverified**. Written
is not working, and an unverified backtest number is not a measurement
of anything.

## The data problem, stated first

The committed fixture, `parity/btcusdt_15m_fixture.json`, is **synthetic
testnet-shaped data**: 120 generated candles in Binance klines JSON
shape, labelled synthetic in `parity/README.md` and `docs/FIXTURE.md`.
It is not recorded market data. A live fetch from the build VM to
`testnet.binance.vision` returned HTTP 451, and CI must not depend on
live network, so the fixture stands in for testnet data in tests and CI.

Consequences that apply to every Step 3 number produced from it:

- It describes invented prices. It proves the arithmetic and plumbing
  behave — parsing, storage, replay, cross detection, fee/slippage
  accounting, Rust/Pirbaba parity — and nothing about BTCUSDT, the
  strategy, or profitability.
- 120 bars at 15m is 30 hours of invented time, minus 20 warm-up bars.
  Any trade count from it is far too small for win rate, expectancy, or
  drawdown to mean anything statistically, even if the prices were real.
- Quoting a fixture result without the word "synthetic" in the same
  sentence is misreporting, however good the number looks.

Real testnet candles fetched later do not fix this by themselves:
testnet prices are not live-market prices, liquidity and fills there
are not representative, and a short sample is still a short sample.

## No look-ahead, as implemented in Step 3

Look-ahead — deciding with information not yet available at that
moment — is the easiest way to manufacture a beautiful, worthless
result. Step 3's specific rules:

1. **Closed candles only.** SMAs are computed from closes of bars that
   have closed. A cross is detected between consecutive closed bars:
   fast moving from at-or-below to above slow (bullish), or the reverse
   (bearish). Exact equality does not change the recorded side.
2. **Next-bar fills.** A cross on closed bar *t* fills at bar *t+1*'s
   open, adjusted adversely by slippage — never at bar *t*'s close,
   which is the very price that produced the signal. Filling at the
   signal close would assume trading at a price only known after the
   fact.
3. **Warm-up is excluded, not seeded.** No signal exists until the slow
   average does, so the first 20 bars (slow period 21 minus one)
   produce nothing. They are not backfilled with future data, and any
   report states the bar count and the warm-up excluded from it.
4. **No future-derived selection.** Symbol, timeframe, and periods were
   fixed by the owner gate before any result existed. Tuning 9/21
   against a dataset and then reporting performance on that same
   dataset is in-sample fitting; if periods are ever swept, the sweep
   and the selection must be disclosed and the chosen values judged on
   data the sweep never saw. Step 3 does no sweep and no walk-forward
   validation — that is a later roadmap step, not a silent omission.
5. **Timestamps and validation.** Candle open times must be
   15m-aligned and strictly increasing, with OHLCV sanity (high ≥
   open/close ≥ low, positive open, non-negative volume) checked on
   every load. Malformed data is an error, never silently repaired,
   reordered, or gap-filled. A silent repair is a silent change to
   what the strategy "saw".

Self-test for any change to this code: could a trader at that
timestamp, with only the feed received up to that moment, have computed
exactly this signal and filled at exactly this modelled price? If not,
it does not go in.

## Fees

Defaults: **10 bps per side** (`--fee-bps`), charged on trade notional
on **both** legs of every round trip, in quote currency. Total fees
paid is printed as its own line, not buried inside net P&L.

- 10 bps is an assumption for arithmetic, not a claim about any venue's
  current maker/taker schedule. Rates change; a rate copied into code
  or a doc silently becomes a wrong assumption later. Reports name the
  rate used, and where a real venue schedule is ever cited it carries
  a source and a checked-on date.
- The model does not distinguish maker from taker. Fills here are
  market-order-style (next open), so the honest assumption is the
  taker side; modelling maker rates for these fills would be optimism.
- No discounts are modelled — no fee-token discount, no volume tier.
  Default is no discount, and any future discount assumption must be
  named in the report that uses it.
- Break-even arithmetic: at 10 bps per leg, a round trip needs a
  favourable move greater than roughly 20 bps plus slippage on both
  fills before it earns anything. MA crossover on 15m bars trades
  often enough that this threshold matters; if average gross win sits
  near it, the report says the edge, if any, is inside the cost noise.
- Setting `--fee-bps 0` is allowed for debugging the arithmetic. A
  zero-fee result must say so in the same sentence as any return
  figure and is never evidence the strategy works.

## Slippage

Default: **5 bps adverse on each fill** (`--slippage-bps`). Buys fill
above the reference price (next bar's open), sells below it. Slippage
is never favourable and never zero by default.

- This is a fixed-bps model: simple, stated, and crude. It does not
  vary with volatility, volume, order size, or time of day, and it
  does not model spread separately — the 5 bps is standing in for
  spread plus adverse movement combined. On real BTCUSDT the spread is
  usually far tighter than 5 bps and slippage on a small market order
  usually smaller; in a fast move both can be far worse. The model is
  a stated assumption to be stress-tested, not a measurement.
- Not modelled at all: partial fills, rejected orders, latency between
  signal and fill beyond the one-bar delay, exchange downtime, and
  minimum-notional or lot-size constraints. A real fill can differ
  from the modelled fill in all of these ways, always adversely in
  expectation.
- Sensitivity check before believing any result: rerun with fees and
  slippage doubled. If the conclusion flips, the conclusion was inside
  the cost assumptions and must be reported that way.

## Metrics: what is printed and what each one cannot say

The Step 3 summary prints: trades, wins, total fees, starting equity
(default 10,000 quote units, `--equity`), final equity, net percent,
max drawdown percent, and any open position quantity. Helpers in
`crates/backtest` additionally cover win rate, expectancy, profit
factor, Sharpe, equity curve, and trade stats for later steps; their
existence is not a claim that Step 3 reports them all.

Honest readings and limits:

- **Net percent** is net of the modelled fees and slippage above, on
  this dataset, over this range, with these assumptions — and only
  ever claimable in that full form. Shorter is marketing.
- **Trades / wins / win rate.** A win is a closed round trip with
  positive net P&L after both legs' fees and slippage. Win rate alone
  says nothing without average win versus average loss (expectancy);
  a 70% win rate with losses three times the wins loses money.
- **Max drawdown percent is sampled at fill bars, not every bar.**
  Intra-trade excursions between fills are invisible to it, so it
  understates true peak-to-trough drawdown. It is a floor on pain,
  not the pain. Reports must not present it as worst-case loss.
- **Open position at the end** is marked at the last close, not
  force-closed, and counts as neither a trade nor a win. Final equity
  therefore includes an unrealised mark that a real exit would pay
  fees and slippage to realise — final equity is slightly optimistic
  whenever a position is open, and the open quantity line exists so
  that is visible rather than hidden.
- **Sharpe and similar ratios**, where computed by the helpers, are
  meaningless on 120 synthetic bars and fragile on any short sample;
  annualising a 15m-bar ratio multiplies noise by a large constant and
  dresses it as precision. Do not quote one from Step 3 data.
- **No benchmark is subtracted.** Net percent is absolute, not excess
  over buy-and-hold BTCUSDT over the same bars. In a rising market a
  long-only strategy can look competent while underperforming simply
  holding; any future performance discussion must show the
  buy-and-hold comparison for the same period alongside.

## What Step 3 does not measure

Stated plainly so absence is not mistaken for coverage:

- No walk-forward or out-of-sample validation.
- No parameter sweep, and therefore no evidence 9/21 is better or worse
  than neighbouring periods.
- No real market data in CI (synthetic fixture, HTTP 451 on live fetch
  from the build VM), and testnet data would not be live-market data
  anyway.
- No paper trading, no order placement, no fills from any venue —
  testnet included. Nothing here has ever traded.
- No risk engine verdict: position sizing is the whole equity per
  entry in the summary arithmetic, with no stop-loss, exposure cap, or
  kill switch evaluated. That is a later step; do not read the summary
  as a sized, risk-managed result.

## Reporting rules

Any Step 3 backtest number leaving this repo — README, release notes,
chat, anywhere — carries all of:

1. Dataset identity: synthetic fixture or fetched testnet candles, bar
   count, date range, warm-up bars excluded.
2. Configuration: BTCUSDT, 15m, fast/slow periods, long-only.
3. Cost assumptions: fee bps per side, slippage bps per fill, fill
   rule (next bar open), starting equity.
4. Code version (commit) and CI status of that commit.
5. Open position at end, if any, and the fill-bar sampling limit on
   drawdown.
6. The sentence: past simulated performance does not predict future
   performance; this is not a profit or accuracy claim.

Losing and flat results get the same prominence as winning ones.
Deleting a bad run, period, or parameter set from a report is
falsification, not editing. If a rerun changes a previously reported
number, both numbers and the reason for the change are reported.

## The bottom line

Step 3 proves a pipeline: testnet-shaped candles in, deterministic
replay, crosses detected without look-ahead, fills modelled at the
next open with fees and slippage charged on both legs, summary printed
with its limits attached. Whether MA crossover 9/21 on BTCUSDT 15m has
any edge after costs is **unknown**, Step 3 does not measure it on real
market data, and nothing in this document or the summary output should
be read as claiming otherwise.
