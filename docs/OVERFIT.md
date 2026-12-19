# Overfitting Warnings: In-Sample vs Out-of-Sample, Parameter Stability

Why a good-looking backtest number in Trading Bot Expert should be
distrusted until it survives data it was not tuned on — and how to read
the Step 4 walk-forward results without fooling ourselves.

Companion to `docs/BACKTEST_HONESTY.md`, which sets the general rules
(no look-ahead, costs stated, losing runs reported). This document is
about one specific failure mode: **overfitting** — fitting the noise in
a particular dataset so well that the result says nothing about any
other data, including the future.

Nothing in this document is a profit or accuracy claim. Every number
below is a measured result on one named dataset under stated cost
assumptions, or it is labelled as an illustration.

## The Step 4 setup this document refers to

- **Data:** recorded BTCUSDT 15-minute candles, September–November
  2026, 8,736 candles, from the `data.binance.vision` public archive,
  integrated as `data/btcusdt_15m_recorded.csv`. Public recorded data
  only: no API keys, no orders, Binance testnet-only execution rules
  unchanged, live trading refused.
- **Strategy family:** long-only moving-average crossover. Signal from
  a closed bar, fill at the next bar's open (no look-ahead).
- **Parameter grid:** fast period in `[5, 9, 12, 21]`, slow period in
  `[21, 30, 50, 100]`, with `fast < slow`. That is 15 valid
  combinations — 15 chances per fold to pick a winner by luck.
- **Walk-forward:** train 30 days, test 7 days, step 7 days, giving
  8 folds over the recorded window. Parameters are selected on the
  train window only; the following test window is then run once with
  those frozen parameters.
- **Costs:** default 10 bps fees + 5 bps slippage per side
  (15 bps total per side), with a sensitivity sweep over total cost
  per side of 0 / 5 / 10 / 15 / 20 bps.
- **Measured out-of-sample result** (coordinator's check on the
  recorded data): the 8 test folds compound to roughly **-18%** at
  15 bps per side, versus roughly **-24%** for buy-and-hold over the
  same out-of-sample span.

Read that result correctly: the strategy **lost money** out of sample.
It lost less than buy-and-hold in a falling market, which is what a
long-only trend filter mechanically tends to do when price declines —
it spends part of the time in cash. "Lost less than holding" is not
evidence of an edge, not a profit claim, and not a reason to trade.
It is one measurement, on one symbol, in one three-month regime that
was mostly down.

## In-sample vs out-of-sample: the gap is the warning

- **In-sample (IS)** performance is measured on the same data used to
  select the parameters. It is biased upward by construction: of the
  15 grid combinations, the one that happened to fit the train
  window's noise best is the one chosen. The IS number answers "how
  well could this family have done with hindsight?", not "how well
  will it do?"
- **Out-of-sample (OOS)** performance is measured on data that played
  no part in selecting the parameters for that fold. It is the only
  number that even begins to estimate future behaviour, and only for
  market conditions similar to the test window.
- **The IS–OOS gap** — IS return minus OOS return, fold by fold and
  in aggregate — is the primary overfitting diagnostic:
  - A small gap, repeated across folds, is consistent with (not proof
    of) parameters capturing something stable.
  - A large positive gap — strong IS, weak or negative OOS — is the
    signature of overfitting: the selection process found noise.
  - A gap that grows as the grid grows is selection bias compounding:
    more combinations means a luckier maximum on train data, with no
    reason for test data to cooperate.

Cautions when computing the gap:

- Compare like with like: same cost assumptions, same fill rules,
  same metric on both sides. An IS number at 0 bps against an OOS
  number at 15 bps manufactures a fake gap; the reverse hides a real
  one.
- Ratios (OOS ÷ IS) are meaningless when IS is near zero or negative,
  which happens in down markets. Prefer the difference, and report
  the raw IS and OOS figures next to it so the reader can see the
  levels, not just the gap.
- IS figures must come from the actual run output for each fold.
  Never estimate, reconstruct, or round an IS number from memory to
  make a report look complete; if a fold's IS metrics were not
  recorded, say so.
- Eight folds is a small sample. One fold is 12.5% of the evidence.
  Averages over 8 folds have wide uncertainty, and a single unusual
  week can dominate the compounded result.

## Parameter stability: plateaus, spikes, and churn

Even with honest walk-forward selection, *which* parameters win each
fold tells us whether there is anything stable to find.

- **Plateau vs spike.** If neighbouring parameter combinations
  (e.g. fast 9 / slow 30 and fast 12 / slow 30) perform similarly on
  train data, the optimum sits on a plateau and small parameter
  changes do not destroy it — a mildly reassuring sign. If one
  combination is dramatically better than all its neighbours, it is
  almost certainly a spike fitted to noise; there is no reason the
  spike's location persists into the test window.
- **Selection churn.** Record the winning combination for every fold.
  If the winner jumps around the grid from fold to fold (fast/slow
  pairs with nothing in common), the selection process is chasing
  noise and each fold's OOS result is effectively a random draw from
  the family. If the same or neighbouring combinations keep winning,
  that is weak evidence of a stable region — weak, because 8 folds
  over one regime cannot establish stability across regimes.
- **Boundary winners.** If the winner repeatedly sits on a grid edge
  (fastest fast, slowest slow), the grid may be truncating the real
  optimum — or the "optimum" is an artefact that would keep moving
  if the grid were extended. Extending the grid after seeing results
  is itself a form of data snooping (see below) and must be treated
  as starting the experiment over, with the old OOS data demoted to
  in-sample.
- **Stability is not profitability.** Perfectly stable parameters can
  lose money steadily — the Step 4 OOS result is negative. Stability
  speaks to whether a measurement is repeatable, not to whether it
  is good.

## How overfitting creeps in anyway

Walk-forward validation reduces overfitting; it does not eliminate
it. Known leak paths, all of which apply here:

1. **Multiple comparisons.** 15 combinations × 8 folds = 120
   selections on overlapping data. Even with no real signal, some
   combinations will look good on train windows by chance, and the
   best-looking OOS folds will be the ones quoted unless reporting
   discipline (all folds, always) is enforced.
2. **OOS reuse.** The moment a human looks at OOS results and changes
   anything — grid, costs, fold lengths, strategy rules — in
   response, that OOS data has influenced the design and is no
   longer out-of-sample. Iterating against a walk-forward report
   converts it into in-sample data with extra steps. The only cure
   is fresh, untouched data for the next evaluation.
3. **Regime narrowness.** September–November 2026 BTCUSDT is one
   symbol in one mostly-falling regime. Parameters stable here may
   be meaningless in a rising, ranging, or high-volatility regime,
   or on any other symbol or timeframe. Generalising from this
   window to "the strategy works" is overfitting to the regime even
   if no parameter was ever tuned.
4. **Cost sensitivity.** A result that only survives at 0–5 bps per
   side but dies at the 15 bps default was never a result; it was a
   cost assumption. Read the 0 / 5 / 10 / 15 / 20 bps sweep as a
   fragility test: the faster performance decays with cost, the more
   of the apparent edge was friction-free fantasy. Note also that
   flat bps slippage is a model, not a measurement — real fills on
   a 15-minute timeframe can be worse, especially around volatile
   bars, and the model cannot know that.
5. **Survivor framing.** Comparing against buy-and-hold only in a
   down market flatters a long-only filter. The honest comparison
   set includes cash (0%, the actual alternative when the strategy
   is out of the market) and buy-and-hold in up markets too. Against
   cash, the Step 4 OOS result is simply -18%.
6. **Warm-up and boundary effects.** Slow periods up to 100 bars on
   15-minute data need 25 hours of warm-up; how indicators are seeded
   at each fold boundary changes early-fold signals. Inconsistent
   warm-up between IS and OOS runs quietly breaks comparability.

## Checklist before believing any number from this system

- [ ] Parameters for each fold were selected on train data only, with
      the grid fixed before the run.
- [ ] All 8 folds are reported, including the worst, with IS and OOS
      figures side by side at identical cost assumptions.
- [ ] The winning combination per fold is listed, and churn /
      boundary behaviour is commented on, not hidden.
- [ ] The cost sensitivity sweep is shown, and any quoted return
      names its bps-per-side assumption in the same sentence.
- [ ] Buy-and-hold **and** cash baselines cover the identical OOS
      span.
- [ ] No design change was made after viewing OOS results without
      demoting that data to in-sample and saying so.
- [ ] The claim is phrased as measured-on-this-dataset, with symbol,
      timeframe, date range, and code version attached.

## What would strengthen the evidence

None of this is done yet, and none of it is promised to change the
conclusion:

- More recorded history spanning rising, ranging, and falling
  regimes, evaluated walk-forward with the grid frozen in advance.
- A final untouched holdout period, opened once, after all design
  decisions are frozen.
- Other symbols and timeframes, reported in full — including the
  ones where the family fails — rather than cherry-picked.
- Paper/testnet forward running, which tests fill realism and
  operational behaviour that recorded-data replay cannot.

Until then, the honest summary of Step 4 is: on recorded BTCUSDT
15-minute data from September–November 2026, a long-only MA-crossover
family with walk-forward-selected parameters lost roughly 18%
out of sample at 15 bps per side across 8 folds, versus roughly 24%
for buy-and-hold and 0% for cash. That is a measurement of one
falling-market window. It demonstrates the validation machinery
works; it does not demonstrate an edge, and it must never be quoted
as one.
