# Step 5 — Strategy Depth: MA vs RSI vs RSI + Regime Filter

Status as of 2026-12-19: Step 5 is being built. Until GitHub Actions CI
is green on the exact commit that contains this document and the code it
describes, Step 5 is **unverified** — written is not working. Where a
measured number belongs, this document carries the literal placeholder
`measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md`; the coordinator fills it in from the verified
run, and until then no result is claimed. This document makes no profit
or accuracy claim, and a strategy that fails the gate below is reported
as having failed.

## Owner gate for this step

The owner set the Step 5 target on 2026-12-19: **strategy depth — RSI
mean-reversion + regime filter**, compared honestly against the Step 4
MA-crossover baseline and buy-and-hold under the same walk-forward gate,
on a longer recorded dataset. Step 4 measured one strategy family over
three months and found no out-of-sample edge in that window; Step 5 asks
whether a different family, with and without a market-regime filter,
does any better over twelve months. The answer may be no, and "no" is a
valid, reportable outcome of this step.

Unchanged from earlier steps:

- **Symbol / timeframe:** `BTCUSDT`, 15m candles.
- **Direction:** long-only. No shorting, no leverage, no margin.
- **Execution venue:** Binance Spot **testnet only**
  (`testnet.binance.vision`). The recorded archive data below is for
  measurement only and is never an order path.
- **No API keys, no orders, live refused.** Nothing in Step 5 places,
  simulates placing, or prepares to place an order on any venue,
  testnet included. Paper trading still lands in its own named step.
- **Zero external dependencies** in the Rust workspace; CI on GitHub
  Actions is the only build/test judge.

## Data: twelve months of recorded candles

Step 5 extends the Step 4 recorded dataset from three months to twelve:

- **Source:** Binance public historical archive (`data.binance.vision`),
  spot monthly klines `BTCUSDT/15m`, December 2025 – November 2026.
- **Coverage:** 2025-12-01 00:00 UTC to 2026-11-30 23:45 UTC,
  **35,040 candles** (365 days × 96 candles/day), no gaps expected;
  900,000 ms spacing is verified on load.
- **Integrity:** each source zip's SHA-256 is verified against Binance's
  published `.CHECKSUM` file before use; the repo CSV's own SHA-256 and
  the full provenance record live in `data/MANIFEST.md` (see also
  `docs/RECORDED_DATA.md` and `docs/DATASET_PROVENANCE.md`).
- The Step 4 three-month window (Sep–Nov 2026) is a subset of this
  dataset, so Step 4 and Step 5 numbers are comparable on the overlap
  but Step 5 folds cover more market regimes.
- The Step 3 synthetic fixture is unchanged and still backs the
  Rust/Pirbaba parity check. It is invented prices and proves plumbing
  only; no Step 5 measurement uses it.
- CI reads the committed CSV only. CI never needs live network, and no
  test fetches the archive.

Twelve months is longer, not long: it is one symbol, one venue's prints,
and at most a handful of regime changes. Anything measured here is a
statement about this dataset, not about BTCUSDT in general and not
about the future.

## Walk-forward protocol

All four contenders are measured under the identical protocol, so the
comparison is apples-to-apples:

- **Folds:** train 30 days, test 7 days, step 7 days → **47 folds** over
  the twelve-month dataset.
- **Parameter selection:** on the train window only. The test window is
  never used to pick parameters, thresholds, or which strategy "won"
  a fold.
- **Signal timing:** signals are computed on closed bars only; fills
  happen at the **next bar's open**. No same-bar fills, no look-ahead.
- **Costs:** fees 10 bps + slippage 5 bps **per side** by default
  (entry and exit each pay both). A sensitivity sweep re-runs the
  comparison at total per-side cost levels of 0 / 5 / 10 / 15 / 20 bps
  so the cost-dependence of every result is visible (see
  `docs/SENSITIVITY.md`).
- **Compounding:** out-of-sample fold returns are compounded across the
  47 test windows in chronological order. That compounded OOS return,
  after costs, is the headline number for each contender.

## The contenders

### (a) MA crossover (Step 4 baseline)

Long while the fast moving average is above the slow one; flat
otherwise. Grid: fast ∈ {5, 9, 12, 21}, slow ∈ {21, 30, 50, 100},
fast < slow → **15 pairs**. This is the same family and grid as Step 4,
re-measured on the longer dataset so the baseline is not stale.

### (b) RSI mean-reversion

Wilder's RSI. Enter long when RSI crosses **below** the entry threshold
(oversold dip); exit when RSI recovers to the exit threshold, or a
stop-loss of 300 bps from entry is hit, or the position has been held
96 bars (24 hours), whichever comes first. Grid: period ∈ {7, 14},
entry threshold ∈ {25, 30, 35}, exit threshold ∈ {50, 60} →
2 × 3 × 2 = **12 combinations**. Stop-loss and max-hold are fixed, not
grid-searched, to limit the degrees of freedom.

### (c) RSI + regime filter

The same 12 RSI combinations, each additionally gated by one of three
regime filters; entries are only allowed while the filter passes
(exits are never blocked by the filter):

1. **Trend filter:** EMA200 slope up over the last 96 bars — only buy
   dips inside an uptrend.
2. **Ranging filter:** ADX14 < 25 — only buy dips when the market is
   not strongly trending.
3. **Volatility gate:** ATR14 / close ≤ 0.004 — only buy dips when
   recent volatility is contained.

12 × 3 = **36 combinations**. The three filters encode different
hypotheses (dip-buying works in uptrends / in ranges / in calm
markets); Step 5 measures which, if any, helps on this data rather than
assuming one.

### (d) Buy-and-hold benchmark

Hold BTCUSDT through each test window, paying the same per-side costs
on entry and exit per fold. This is the bar every active strategy must
clear to justify its trading; beating cash but losing to buy-and-hold
in a rising market is not an edge.

## The pass gate

A strategy **passes Step 5 only if its out-of-sample compounded return
across the 47 folds is positive after costs** at the default cost level
(10 bps fees + 5 bps slippage per side). That is the whole gate:

- Positive OOS after costs → passes, and the number is reported with
  its sensitivity sweep and fold-by-fold breakdown.
- Zero or negative OOS after costs → fails, and is reported as
  negative, in the headline, not buried in a footnote.
- Passing this gate is **not** a profitability claim. It means one
  strategy family, with train-selected parameters, did not lose money
  after modeled costs on this one twelve-month dataset. It says
  nothing about live trading, other symbols, other periods, or real
  fill quality, and it does not authorize live execution — which
  remains refused.
- Failing this gate does not get relitigated by widening the grid,
  relaxing costs, or cherry-picking folds after seeing the result.
  Grid or protocol changes belong to a future named step, decided
  before its results are seen.

## Results (to be filled by the coordinator)

Measured on the twelve-month recorded dataset under the protocol above.
Every cell is a placeholder until the coordinator inserts the verified
numbers from the CI-green run:

| Contender | Grid size | OOS compounded return (default costs) | Pass gate |
| --- | --- | --- | --- |
| (a) MA crossover | 15 | measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md | measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md |
| (b) RSI mean-reversion | 12 | measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md | measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md |
| (c) RSI + regime filter | 36 | measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md | measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md |
| (d) Buy-and-hold | — | measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md | benchmark |

Further coordinator-filled measurements:

- Per-fold OOS returns and selected parameters, per contender:
  measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md
- Trade counts and win/loss breakdown, per contender:
  measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md
- Cost sensitivity at 0 / 5 / 10 / 15 / 20 bps per side, per contender:
  measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md
- Per-filter breakdown for contender (c) (EMA200 slope / ADX14 /
  ATR gate): measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md
- Rust/Pirbaba parity verdict for the Step 5 signal logic:
  measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md
- CI run identifier and test counts for the verifying commit:
  measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md

## Limits, stated plainly

- **One symbol, one venue, one year.** 35,040 candles is more than
  Step 4's 8,736, but it is still a single market path. Regime labels
  fit this path; they may not transfer.
- **Grid search overfits.** 15 + 12 + 36 = 63 combinations, re-selected
  every fold, is a lot of chances to fit noise. Train-only selection
  and test-only scoring contain this; they do not eliminate it. See
  `docs/OVERFIT.md`.
- **Modeled costs are not real costs.** Flat bps fees + slippage ignore
  spread variation, partial fills, latency, and exchange outages. Real
  execution would be worse in ways this backtest cannot see.
- **Next-open fills are optimistic in fast moves** and pessimistic in
  others; either way they are a model, not a fill record.
- **No risk engine yet.** Position sizing is all-in/all-out long-only
  for measurement; drawdown limits, kill switches, and paper trading
  are later named steps, not Step 5.
- **Nothing here trades.** No orders, no keys, testnet-only execution
  boundary unchanged, live refused. A passing gate changes none of
  that; it only informs what the owner may choose to name next.

## What Step 5 does not do

- No new symbol, timeframe, or venue.
- No shorting, leverage, derivatives, or market-making.
- No machine learning, no parameter auto-tuning beyond the fixed grids
  above.
- No paper trading and no order placement of any kind.
- No profitability or accuracy claim, in this document or in any
  summary derived from it.
