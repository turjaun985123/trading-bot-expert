# Results — Step 5: Strategy Depth

Results template for Step 5. This document defines exactly how the
Step 5 comparison is reported: which strategies, on what data, under
what costs, against what benchmark, and by what pass gate. Every
measured value is the literal placeholder `measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md`
until the coordinator fills it from a verified run. A placeholder is
not a result, and no conclusion may be drawn from this document while
placeholders remain.

**No number in this document is a profit claim, an accuracy claim, or
a prediction.** A backtest describes a strategy's arithmetic on one
historical sample. It does not promise, imply, or estimate future
returns, and it is never approval to trade live. Execution remains
Binance Spot testnet-only; no orders were placed, no API keys were
used, and live trading remains refused.

Until GitHub Actions CI is green on the exact commit containing this
document and the code it describes, Step 5 is **unverified**. Written
is not working. If a coordinator check and the Rust run disagree
beyond stated rounding, that disagreement is a bug to investigate,
not a number to average away.

## The gated comparison

Step 5 compares exactly the following, fixed before results existed.
The grids were not widened, narrowed, or re-centred after seeing
results; if a future step changes a grid, that is a new comparison
and must be reported as one.

- **Symbol / timeframe:** `BTCUSDT`, 15m candles, long-only. No
  strategy in this step shorts.
- **(a) MA crossover:** fast period in `[5, 9, 12, 21]`, slow period
  in `[21, 30, 50, 100]`, restricted to `fast < slow` — 15 pairs. A
  bullish cross buys when flat; a bearish cross sells when holding.
- **(b) RSI mean-reversion:** Wilder RSI, period in `[7, 14]`; buy on
  a cross below threshold in `[25, 30, 35]`; exit when RSI reaches
  `[50, 60]`, or on a 300 bps stop-loss, or after a maximum hold of
  96 bars — 12 combinations. Which exit fired is part of the result
  and is reported per strategy below.
- **(c) RSI + regime filter:** the same 12 RSI combinations crossed
  with three regime filters — 36 combinations:
  1. EMA200 slope up over 96 bars (trend gate),
  2. ADX14 < 25 (ranging gate),
  3. ATR14 / close <= 0.004 (volatility gate).

  Each regime is reported separately as well as in aggregate. A
  combined figure that hides which filter did the work is
  misreporting.
- **(d) Buy-and-hold:** the benchmark, computed per fold over the
  same out-of-sample windows. A strategy figure quoted without its
  benchmark is misreporting.
- **Walk-forward schedule:** train 30 days, test 7 days, step 7 days,
  47 folds. Parameters are selected on the train window only, then
  applied unchanged to the following test window. Test-window data
  never influences selection for that fold.
- **No look-ahead:** signals use closed bars only; a signal on closed
  bar *t* fills at bar *t+1*'s open, adjusted adversely by slippage —
  never at bar *t*'s close, the price that produced the signal.
- **Costs (default):** fees 10 bps plus slippage 5 bps, charged per
  side — 15 bps total cost per side, 30 bps per round trip.
- **Cost sensitivity:** the same walk-forward re-run at total cost
  per side of 0, 5, 10, 15, and 20 bps, for every strategy. The
  0 bps row exists to show cost drag; it is not an achievable cost.

## The data

- **Source:** Binance public historical archive, spot monthly klines
  `BTCUSDT/15m`, checksum-verified against the archive's published
  checksums. The manifest entry and hashes are recorded by the
  coordinator: `measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md`.
- **Period:** 2025-12-01 to 2026-11-30 (12 months).
- **Candles:** 35,040 at 15m spacing. Gap check result:
  `measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md`.
- **Dataset file and SHA-256:** `measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md`.

This archive data is used for backtest and walk-forward only. It is
never used to place orders, and it does not change the testnet-only
execution boundary. CI reads the committed file only; CI never needs
live network.

## The pass gate

**A strategy passes only if its out-of-sample compounded return is
positive after costs, at the default 15 bps per side.** That is the
whole gate. Beating buy-and-hold while losing money is a fail.
Winning at 0 bps and losing at 15 bps is a fail. A positive
in-sample (train) result with a negative out-of-sample result is a
fail, and the gap between the two is itself reported as evidence of
overfitting.

Negative results are reported as negative, in the same tables, with
the same prominence as positive ones. If every strategy fails, the
headline of this document is that every strategy failed. Passing
this gate is not evidence of an edge, of skill, or of future
performance, and it is not approval for live trading, paper trading
with real funds, or position sizing of any kind.

| Strategy | OOS compounded return (default costs) | Buy-and-hold, same folds | Verdict |
|---|---|---|---|
| (a) MA crossover | `measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md` | `measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md` | `measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md` |
| (b) RSI mean-reversion | `measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md` | `measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md` | `measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md` |
| (c) RSI + regime filter | `measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md` | `measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md` | `measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md` |
| (d) Buy-and-hold (benchmark) | `measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md` | — | benchmark, not gated |

Each verdict cell is filled with the word PASS or FAIL by the rule
above, applied mechanically. No other wording ("near pass",
"promising", "effectively passed") is permitted.

## Run identification

Every table below belongs to one run, identified here. A table
without this identification is an anecdote.

- Date run (UTC): `measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md`
- Commit: `measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md`
- CI run: `measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md` (must be green on that exact
  commit)
- Dataset SHA-256: `measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md` (must match the data
  manifest)
- Command / flags: `measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md`
- Pirbaba parity check, where required: `measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md`

## Per-strategy aggregate out-of-sample results

Default costs (15 bps per side), all 47 folds compounded. Every cell
is filled from program output, never typed from memory or rounded
toward a better story.

### (a) MA crossover — 15 pairs

| Measure | Strategy | Buy-and-hold |
|---|---|---|
| Compounded OOS return | `measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md` | `measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md` |
| Number of trades (all folds) | `measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md` | n/a |
| Win rate | `measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md` | n/a |
| Average win / average loss | `measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md` | n/a |
| Max drawdown (OOS equity curve) | `measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md` | `measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md` |
| Time in market (% of OOS bars) | `measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md` | 100% |
| Total costs paid (bps of equity) | `measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md` | `measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md` |
| Folds with positive OOS return | `measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md` | `measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md` |
| Best / worst fold return | `measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md` | `measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md` |

Selection frequency (how often each of the 15 fast/slow pairs won its
train window): `measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md`. If the winning pair changes
most folds, say so plainly — unstable selection is itself a result,
and usually means the grid is fitting noise in each train window
rather than finding a durable parameter.

### (b) RSI mean-reversion — 12 combinations

| Measure | Strategy | Buy-and-hold |
|---|---|---|
| Compounded OOS return | `measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md` | `measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md` |
| Number of trades (all folds) | `measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md` | n/a |
| Win rate | `measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md` | n/a |
| Average win / average loss | `measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md` | n/a |
| Max drawdown (OOS equity curve) | `measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md` | `measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md` |
| Time in market (% of OOS bars) | `measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md` | 100% |
| Total costs paid (bps of equity) | `measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md` | `measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md` |
| Folds with positive OOS return | `measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md` | `measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md` |
| Best / worst fold return | `measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md` | `measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md` |
| Exits by RSI target / stop-loss / max-hold | `measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md` | n/a |
| Average holding period (bars) | `measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md` | n/a |

Selection frequency across the 12 combinations:
`measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md`. The exit breakdown matters: a variant
whose exits are mostly stop-losses is a different strategy in
practice from one whose exits are mostly RSI targets, whatever the
headline return says.

### (c) RSI + regime filter — 36 combinations, by regime

| Measure | EMA200 slope gate | ADX14 < 25 gate | ATR14/close gate | All regimes |
|---|---|---|---|---|
| Compounded OOS return | `measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md` | `measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md` | `measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md` | `measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md` |
| Number of trades | `measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md` | `measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md` | `measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md` | `measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md` |
| Win rate | `measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md` | `measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md` | `measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md` | `measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md` |
| Max drawdown | `measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md` | `measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md` | `measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md` | `measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md` |
| Time in market (% of OOS bars) | `measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md` | `measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md` | `measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md` | `measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md` |
| Folds with positive OOS return | `measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md` | `measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md` | `measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md` | `measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md` |
| Share of OOS bars the gate allowed trading | `measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md` | `measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md` | `measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md` | `measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md` |

Buy-and-hold over the same folds, for comparison with every column
above: `measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md`.

Selection frequency across the 36 combinations, and how often each
regime filter won its train window: `measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md`. A
filter that "wins" by keeping the strategy out of the market almost
entirely has not improved the strategy; it has replaced it with
cash, and the time-in-market row must make that visible.

### (d) Buy-and-hold benchmark

| Measure | Value |
|---|---|
| Compounded return over the OOS folds | `measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md` |
| Return over the full 12-month dataset | `measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md` |
| Max drawdown (OOS equity curve) | `measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md` |
| Folds with positive return | `measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md` |
| Best / worst fold return | `measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md` |

The full-dataset figure and the OOS-fold figure cover different
periods (the folds exclude the initial train window); they are never
interchanged when quoting a strategy against its benchmark.

Win rate is reported in the tables above because readers ask for it,
not because it means much: it carries a wide confidence interval at
these trade counts, and a high win rate with larger average losses
still loses money. Expectancy per trade, if quoted anywhere, must
show its trade count.

## Per-fold results

The full 47-fold table — fold, train window, test window, selected
parameters per strategy, trades, OOS return, buy-and-hold return,
max drawdown — is attached from program output:
`measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md`. It is not summarised away. Fold returns
are not independent observations of a stable process: adjacent folds
share market regime, and a strategy that wins in one regime and
loses in another will show it here before it shows in any aggregate.

## Cost sensitivity

Same folds, same selection rule, only total cost per side varies.
Whether selection is re-run per cost level or held fixed is stated
here: `measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md`. The pass gate is evaluated at the
default 15 bps row only; the other rows show how much of each result
is cost drag.

| Total cost per side | (a) MA crossover | (b) RSI | (c) RSI + regime | (d) Buy-and-hold |
|---|---|---|---|---|
| 0 bps | `measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md` | `measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md` | `measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md` | `measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md` |
| 5 bps | `measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md` | `measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md` | `measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md` | `measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md` |
| 10 bps | `measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md` | `measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md` | `measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md` | `measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md` |
| 15 bps (default, gated) | `measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md` | `measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md` | `measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md` | `measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md` |
| 20 bps | `measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md` | `measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md` | `measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md` | `measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md` |

Trade counts and max drawdown per cost level, per strategy:
`measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md`. If a strategy only "works" at costs below
what a real account pays, it does not work. Slippage in live markets
is also not a fixed 5 bps: it varies with volatility, size, and
venue, and gaps through the next open are not modelled beyond the
fixed charge.

## Honest limits of this result

1. **One symbol, one year, one sample.** Twelve months of BTCUSDT is
   more than Step 4's single quarter, but it is still one historical
   path. Nothing here generalises to other symbols, timeframes, or
   future periods, and a different year can flip every sign in the
   tables above.
2. **Multiple comparisons.** Step 5 tests three strategy families
   with 15, 12, and 36 parameter combinations. Walk-forward
   selection happens on train windows only, but choosing which
   family to report, extend, or celebrate after seeing OOS results
   reintroduces selection bias at the family level. All families are
   therefore reported, including the losers, and the best-looking
   family is not evidence of anything by itself.
3. **Selection stability is part of the result.** If winning
   parameters churn fold to fold, the walk-forward is mostly
   re-fitting noise. The selection-frequency figures above must be
   read beside the returns, not after them.
4. **Regime filters can flatter by abstention.** A gate that keeps
   the strategy in cash through a falling market mechanically beats
   holding and may beat the unfiltered strategy, without any entry
   or exit being better. Time-in-market and gate-open share are
   reported precisely so this cannot hide.
5. **Costs are modelled, not measured.** Fixed bps per side, fills
   at next open plus slippage. No order-book depth, no partial
   fills, no funding, no taxes, no exchange outages, no latency
   beyond one bar. Real fills would differ, usually for the worse.
   Mean-reversion entries buy into falling prices, where real
   slippage and gap risk are at their worst; the fixed charge is
   most optimistic exactly where strategy (b) trades.
6. **Stop-loss and max-hold are bar-close rules.** The 300 bps stop
   and 96-bar cap act on closed-bar information and fill at the next
   open under the same no-look-ahead rule. Intrabar breaches and
   gap-through-stop fills are not modelled, so realised losses on
   stop exits could exceed 300 bps.
7. **Recorded data is not a live feed.** Archive klines are clean
   and complete. A live system sees delayed, dropped, and revised
   data, and testnet prices differ from live prices. None of that
   is tested here, and no order of any kind was placed.
8. **No risk conclusion.** Max drawdown over one year says little
   about tail risk. Position sizing, leverage, and liquidation are
   out of scope and unmodelled; nothing here sizes a real position.
9. **Unverified until CI is green.** These tables are placeholders
   until the coordinator fills them from a run whose commit and CI
   run are recorded above, with Pirbaba parity matching where
   required.

## How to quote these results

Allowed, once placeholders are filled from the verified run: "On
recorded BTCUSDT 15m data, Dec 2025–Nov 2026, a 47-fold walk-forward
(train 30d / test 7d, 15 bps/side costs) gave OOS compounded returns
of [a] for MA crossover, [b] for RSI mean-reversion, and [c] for RSI
with regime filters, versus [d] for buy-and-hold over the same folds;
by the pre-set gate (positive OOS after costs), the verdicts were
[PASS/FAIL per strategy]."

Not allowed: quoting one strategy without the others and the
benchmark; dropping the period, the costs, or a negative sign;
annualising or projecting any figure; any "accuracy", "win-rate
edge", or expected-return phrasing; describing a FAIL as promising;
any suggestion that a PASS supports live trading. If a summary
cannot fit the qualifiers, it cannot carry the number.

## Coordinator measured results (2026-12-19)

Reference computation over the committed 12-month dataset, reproduced
by the Rust engine in CI tests (sanity bands) and by
`trading-bot strategy-compare`. Train 30d / test 7d / step 7d, 47
folds, fees 10bps + slippage 5bps per side unless stated.

| Family | Grid | OOS compounded | Buy-hold | Trades | Win rate | Positive folds | Mean IS-OOS gap | Distinct params | Passed |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| MA crossover | 15 | -53.85% | -41.51% | 265 | 22.3% | 12/47 | -2.72pp | 7 | **FAIL** |
| RSI reversion | 12 | -53.33% | -41.51% | 158 | 47.5% | 14/47 | +0.96pp | 6 | **FAIL** |
| RSI + regime | 36 | -21.73% | -41.51% | 81 | 46.9% | 10/47 | +2.48pp | 13 | **FAIL** |
| Buy-and-hold | 1 | -41.51% | -41.51% | 47 | n/a | n/a | n/a | 1 | **FAIL** |

Cost sensitivity, OOS compounded % at total cost per side
0/5/10/15/20 bps (selection re-run at each cost level):

- MA: -29.02 / -24.11 / -41.27 / -53.85 / -62.23 (non-monotonic at low
  cost because train selection itself changes with cost level)
- RSI: -20.54 / -33.77 / -49.56 / -53.33 / -56.38
- RSI+regime: -10.01 / -20.91 / -26.01 / -21.73 / -21.35

Verdict, plainly: **no family passes the gate.** RSI+regime loses
materially less than plain RSI, MA, and buy-and-hold, with far fewer
trades (81 vs 158/265) and a worst fold of -4.79% (vs -16.14% plain
RSI, -9.03% MA) — the regime filter is doing real work as a loss
limiter. But it is still negative out-of-sample, and still negative
(-10.01%) even at zero cost, so cost is not the explanation. With 63
combinations tried across 47 selection events, even the regime
family's relative advantage carries best-of-grid bias. This is one
symbol, one year, mostly a downtrend year (buy-and-hold -41.51% over
the OOS windows); it says nothing proven about other regimes, and it
is not approval to paper or live trade any of these families as-is.
