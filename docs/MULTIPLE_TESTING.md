# Multiple Testing: 63 Combinations × 47 Folds

Why the best-looking number in the Step 5 comparison must be read as
the maximum of many noisy draws, not as a clean measurement — and what
the Step 5 pass gate does and does not protect against.

Companion to `docs/STEP5.md` (the protocol and the gate),
`docs/OVERFIT.md` (in-sample vs out-of-sample, parameter stability),
and `docs/BACKTEST_HONESTY.md` (the general reporting rules). This
document is about one specific bias: **multiple testing**, also called
the best-of-grid or winner's-curse problem. Search enough parameter
combinations and one of them will look good by chance alone, even if
none of them has any real edge.

Nothing here is a profit or accuracy claim. Where a measured number
belongs, this document carries the literal placeholder
`measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md`; the coordinator fills it in from the
verified run. Until then, no result is claimed, and a negative result
will be reported as negative.

## The count, stated exactly

Step 5 evaluates three strategy families on recorded BTCUSDT 15m
candles (2025-12-01 to 2026-11-30, 35,040 candles, Binance public
archive, checksum-verified), long-only, closed-bar signal, next-open
fill, default costs 10 bps fees + 5 bps slippage per side:

| Family | Grid | Combinations |
| --- | --- | --- |
| (a) MA crossover | fast `[5, 9, 12, 21]` × slow `[21, 30, 50, 100]`, fast < slow | 15 |
| (b) RSI mean-reversion | Wilder RSI period `[7, 14]` × buy cross below `[25, 30, 35]` × exit RSI ≥ `[50, 60]` (or 300 bps stop-loss, or 96-bar max hold) | 12 |
| (c) RSI + regime filter | the same 12 RSI combinations × regime `[EMA200 slope up over 96 bars, ADX14 < 25, ATR14/close ≤ 0.004]` | 36 |
| **Total** | | **63** |

Walk-forward protocol: train 30 days, test 7 days, step 7 days,
**47 folds**, parameters selected on the train window only. Buy-and-hold
is the per-fold benchmark and has no grid.

So the arithmetic of selection is:

- **63 candidate combinations** are scored on train data in every fold:
  63 × 47 = **2,961 candidate-fold train evaluations**.
- Each family picks one winner per fold, so there are 3 × 47 = **141
  selection events** (47 per family), each choosing the best of 15, 12,
  or 36 candidates respectively.
- After the run, the three families are compared against each other
  and against buy-and-hold. Picking the best of the three families is
  one more selection layer on top of the 141.

That is the honest denominator. Any sentence of the form "the best
combination returned X" is silently standing on 2,961 scored
candidates and 141 winner-picks, and must be read that way.

## Best-of-grid bias: the winner's curse

Each combination's train-window return is a noisy estimate: true
behaviour (possibly zero edge) plus the luck of that particular
30 days. Selecting the maximum of many noisy estimates does not select
the best true behaviour; it preferentially selects the luckiest noise.
Consequences that hold even if every combination is worthless:

- **The winning train return is biased upward by construction.** The
  maximum of 15, 12, or 36 draws sits above the typical draw, and the
  bias grows with grid size and with the variance between
  combinations. A strong in-sample number for the selected combination
  is therefore expected under pure noise and is, on its own, evidence
  of almost nothing.
- **Bigger grids get a bigger head start.** Family (c) selects the
  best of 36 where family (b) selects the best of 12, on the same
  train data. Family (c) will tend to post the better train numbers
  even if the regime filters add nothing, purely because it had more
  chances to get lucky. In-sample comparisons across families with
  different grid sizes are not apples-to-apples, and must not be
  quoted as if they were.
- **The bias reappears at the family level.** Walk-forward testing
  keeps each fold's test window out of that fold's selection, which
  contains the within-fold bias. But once all 47 out-of-sample folds
  are in, choosing "the winning family" is selecting the maximum of
  three out-of-sample results — a smaller selection, but the same
  mechanism. The best family's compounded OOS return is an upward-
  biased estimate of what that family would do on future data,
  because it was picked for being the best on this data.
- **Quoting the single best combination over the full period is the
  worst version.** A combination chosen because it won over the whole
  twelve months was selected using the test data too. That number is
  in-sample with extra steps and must never be presented as a
  walk-forward result.

An illustration of scale, labelled as illustration and not a
measurement: if 63 *independent* combinations were each given a test
with a 5% false-positive rate under a no-edge null, the chance that at
least one of them looks significant would be 1 − 0.95^63 ≈ 96%. The
Step 5 combinations are not independent (see below), so that figure
does not apply directly — but it shows why "one of them looked good"
is the default outcome of a wide grid, not a discovery.

## Why the naive corrections do not just fix this

- **The combinations are correlated.** Neighbouring MA pairs trade
  almost the same bars; the 36 combinations of family (c) are 12 RSI
  cores under three overlapping gates; all families trade the same
  symbol over the same weeks. The effective number of independent
  bets is smaller than 63, by an amount nobody has measured here.
  Corrections that assume independence (a plain Bonferroni split of a
  significance level across 63, for example) would be conservative in
  one direction and still not answer the real question, because:
- **There is no p-value to correct.** Step 5 reports compounded
  returns after modeled costs, not a test statistic against a stated
  null distribution. No null distribution, deflated-Sharpe adjustment,
  reality-check / SPA test, or block bootstrap is implemented in this
  step. Inventing a significance claim after the fact would be worse
  than reporting the raw return with its selection denominator
  attached.
- **The folds are not independent either.** Adjacent train windows
  overlap by 23 of 30 days, so consecutive selections share most of
  their data; test windows are adjacent weeks of one market path, so
  a single regime can dominate many folds at once. 47 folds is more
  evidence than Step 4's 8, but it is not 47 independent experiments.
- **The cost sensitivity sweep multiplies looks, not evidence.**
  Re-running at total per-side costs of 0 / 5 / 10 / 15 / 20 bps shows
  fragility; it does not create five independent confirmations. A
  result that is positive only at the cheapest cost levels is a cost
  assumption, not an edge, and the gate below is judged at the
  default cost level regardless.

What walk-forward selection *does* buy, stated plainly: within each
fold, the parameters were frozen before the test window was scored,
so each fold's OOS return is an honest score of that fold's selection
procedure. That is a real protection and the reason the protocol is
built this way. It does not protect against choosing among families,
grids, or protocol variants after seeing OOS results — that choice
converts the OOS data into design input, and the only cure is fresh,
untouched data.

## The pass gate, and its limits

The Step 5 gate, fixed before results are seen:

> A strategy passes only if its out-of-sample compounded return across
> the 47 folds is **positive after costs** at the default level
> (10 bps fees + 5 bps slippage per side).

Reading the gate correctly:

- **Positive means passes; zero or negative means fails**, and a
  failure is reported as negative in the headline, not buried. The
  gate is not moved, the grid is not widened, and costs are not
  relaxed after the numbers are known. Any such change is a future
  named step, decided before its results are seen, and it demotes
  this dataset to in-sample for the new design.
- **Passing is necessary, not sufficient.** The gate is a sign test on
  one compounded number. It carries no significance threshold, no
  drawdown or risk adjustment, and no requirement to beat
  buy-and-hold. A marginally positive return — within the noise that
  63 combinations × 47 folds generates by chance — passes the letter
  of the gate and must still be reported as marginal, with its fold
  distribution and cost sensitivity next to it, not as an edge.
- **Beating buy-and-hold is a separate question from passing.**
  Against cash, the alternative to trading is 0%. Against
  buy-and-hold, an active long-only strategy in a rising market must
  overcome both its costs and its time out of the market. Both
  baselines are reported per fold so neither comparison can be
  cherry-picked after the fact.
- **Passing is not a profitability claim.** It would mean one family,
  with train-selected parameters, did not lose money after modeled
  costs on this one twelve-month BTCUSDT dataset. It says nothing
  about live trading, other symbols, other periods, or real fill
  quality. Execution remains Binance Spot testnet-only, with no
  orders, no keys, and live trading refused, whatever the gate says.

## Reporting discipline for this step

To keep the selection denominator visible, the Step 5 report must
include, for every family — not only the best one:

- OOS compounded return after default costs, and the pass/fail
  verdict against the gate: measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md
- Buy-and-hold OOS compounded return over the identical folds:
  measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md
- Per-fold OOS returns and the combination selected in each fold, so
  selection churn and boundary winners are visible:
  measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md
- The in-sample (train) return of each selected combination beside
  its OOS return, so the IS–OOS gap — the overfitting diagnostic —
  can be read fold by fold: measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md
- The distribution across combinations, not just the winner (for
  example the median combination's result and how many of the 63 were
  positive on train data), so the reader can see whether the winner
  is a plateau or a spike: measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md
- The per-filter breakdown inside family (c) — EMA200 slope, ADX14,
  ATR gate reported separately, including the filters that did badly:
  measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md
- Cost sensitivity at 0 / 5 / 10 / 15 / 20 bps per side for every
  family, with the default-cost figure identified as the gate figure:
  measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md
- Trade counts per family, since a compounded return built on very
  few trades is a small-sample draw whatever its sign:
  measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md

If any of these were not recorded by the run, the report says so
plainly rather than reconstructing them.

## What would strengthen the evidence

None of this is done in Step 5, and none of it is promised to change
the conclusion:

- A final untouched holdout — future recorded data, opened once,
  after the family, grid, and gate are frozen. This is the only
  measurement the 2,961 train evaluations cannot have contaminated.
- A pre-registered single combination (or single family) carried
  forward, so the next evaluation has a selection denominator of one
  instead of 63.
- A multiple-testing-aware statistic (for example a reality-check /
  SPA procedure or a deflated Sharpe ratio) implemented and reviewed
  as its own named step, with its null hypothesis stated — not
  bolted on after seeing which family won.
- Other symbols and timeframes reported in full, including failures,
  rather than the symbol where the grid happened to look best.
- Paper/testnet forward running in its own named step, which tests
  fill realism that recorded-data replay cannot.

## Limits, stated plainly

- One symbol, one venue's prints, one twelve-month path. 47 folds of
  BTCUSDT 15m data contain at most a handful of regime changes, and
  every combination was selected against that same path.
- Modeled costs are flat bps; real spread, partial fills, latency,
  and outages are absent, and next-open fills are a model, not a fill
  record. Real execution would be worse in ways this measurement
  cannot see.
- Position sizing is all-in/all-out long-only for measurement; there
  is no risk engine in this step, so the gate says nothing about
  drawdown tolerance or capital safety.
- The selection counts above (63 combinations, 141 selection events,
  2,961 candidate-fold evaluations) are exact arithmetic from the
  fixed grids and fold count. Every performance figure is
  measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md until the coordinator inserts the verified
  run output; no performance number in this document should be quoted
  before then.
