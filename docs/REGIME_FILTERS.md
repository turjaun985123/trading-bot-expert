# Regime Filters — Step 5 Definitions and Thresholds

Exact definitions of the three regime filters used by Step 5 contender
(c), RSI mean-reversion + regime filter. This document pins down the
arithmetic, the thresholds, the warm-up rules, and the failure modes so
that a result labelled "EMA200 slope", "ADX ranging", or "ATR gate"
means one specific thing and can be reproduced or refuted.

Companion documents: `docs/STEP5.md` (the Step 5 programme),
`docs/RESULTS_STEP5.md` (measured outcomes), `docs/WALK_FORWARD.md`
(fold construction), `docs/BACKTEST_HONESTY.md` (reporting rules).

Nothing in this document is a profit or accuracy claim. A regime
filter is a hypothesis about when *not* to trade; whether any of the
three hypotheses survived contact with recorded data is a measured
question, answered only in `docs/RESULTS_STEP5.md`. Execution remains
Binance Spot **testnet-only**; these backtests place no orders, need
no API keys, and live endpoints are refused.

## Where the filters sit in Step 5

Step 5 compares, by walk-forward on recorded BTCUSDT 15m data
(2025-12-01..2026-11-30, 35,040 candles, Binance public archive,
checksum-verified; train 30d / test 7d / step 7d, 47 folds,
parameters selected on train only):

- (a) MA crossover — 15 parameter pairs,
- (b) RSI mean-reversion — 12 combinations (Wilder RSI period 7/14,
  buy on cross below 25/30/35, exit at RSI >= 50/60, stop-loss
  300 bps, or max-hold 96 bars),
- (c) RSI + regime filter — the same 12 RSI combinations crossed
  with the three filters defined here: 36 combinations,
- (d) buy-and-hold benchmark per fold.

Each filter is a **separate variant**, not a stack: a (c) combination
uses exactly one of the three gates. "All three at once" is not a
Step 5 contender and no result may be reported as if it were.

All strategies are long-only. Signals are computed on **closed bars
only** and fill at the **next bar's open**, with fees 10 bps +
slippage 5 bps per side by default (sensitivity at 0/5/10/15/20 bps
total per side). The pass gate is unchanged: a strategy passes only
if its out-of-sample compounded return is positive after costs.
Negative results are reported as negative.

## Rules common to all three filters

1. **Entry gate only.** A filter decides whether an RSI buy signal
   may open a position. It never forces an exit: once in a position,
   the exit rules of contender (b) apply unchanged (RSI exit,
   300 bps stop-loss, 96-bar max-hold), even if the regime gate
   closes mid-trade. A filter that also exited positions would be a
   different strategy and would need its own contender row.
2. **Evaluated on the signal bar.** The gate is read from indicator
   values computed through the close of bar *t*, the same closed bar
   that produced the RSI cross. The fill, if the gate passes, is at
   bar *t+1*'s open. Reading the gate from bar *t+1* or later would
   be look-ahead.
3. **Undefined means closed.** During indicator warm-up, or if any
   input bar is missing or non-finite, the gate value is undefined
   and undefined **fails closed**: no entry. Warm-up bars are never
   traded and never counted as "filter passed".
4. **Indicator state may precede the fold; P&L may not.** Indicator
   state (EMA, ADX, ATR) is a function of closed bars up to *t* and
   may be warmed up on bars before a fold's test window. Those bars
   contribute no trades and no return to the fold. The same rule
   applies to train and test windows, so neither side gets a
   warm-up advantage the other lacks. If a run instead restarts
   indicators at each fold boundary, that deviation must be stated
   wherever its numbers appear, because it changes which early-fold
   entries are eligible.
5. **Thresholds are fixed, not tuned.** The numbers 200, 96, 14, 25,
   and 0.004 below are fixed a priori for Step 5. They are **not**
   part of the train-window grid: walk-forward selection chooses
   among the 36 combinations (including which of the three gates),
   but it does not search over threshold values. Tuning thresholds
   on the same data that judges them would add a hidden dimension
   of overfitting on top of the 36-combination selection.
6. **No hysteresis.** Each gate is a plain comparison against its
   threshold on each bar. There is no dead-band, confirmation count,
   or minimum dwell time. A gate can therefore flicker open/closed
   on consecutive bars near its threshold; that behaviour is part of
   what is being measured, not a bug to be smoothed away after the
   fact.
7. **Equality is defined per filter** (see each section). The
   boundary cases are measure-zero on real prices but decide
   synthetic-fixture and parity behaviour, so they are pinned here
   rather than left to implementation accident.

## Filter 1 — EMA200 slope up over 96 bars (trend gate)

**Hypothesis.** Buying RSI dips works better (or loses less) when the
longer trend is rising than when it is falling — i.e. the filter
keeps the strategy out of sustained downtrends, where oversold
readings can stay oversold for a long time ("catching a falling
knife").

**Definition.**

- EMA200 over close prices, smoothing factor `k = 2 / (200 + 1)`,
  seeded with the simple average of the first 200 closes, then
  `EMA_t = k * close_t + (1 - k) * EMA_{t-1}`.
- Slope is the plain difference over 96 bars — 24 hours at 15m —
  not a per-bar rate and not normalised by price:
  `slope_t = EMA200_t - EMA200_{t-96}`.
- **Gate passes iff `slope_t > 0`** (strictly). A flat EMA
  (`slope_t == 0`) fails the gate: "not falling" is not "rising".

**Warm-up.** The first defined EMA200 needs 200 closes; the first
defined slope needs a further 96 bars, i.e. 296 closes before the
gate can pass at all. Per common rule 4, that history may come from
bars before the fold window; without it, roughly the first 3.1 days
of any window are entry-ineligible under this gate.

**What it does not check.** The gate says nothing about where price
sits relative to the EMA200 — price can be far below a still-rising
EMA200 after a sharp drop, and the gate passes. It also says nothing
about slope magnitude: a rise of one tick over 96 bars passes exactly
like a steep climb. Both are deliberate simplifications of a binary
gate, and both limit what a good result under this filter would
prove.

**Known failure modes.**

- **Lag.** EMA200 slope turns up well after a bottom and keeps
  pointing up well into a decline. The gate will block some
  recoveries and admit some late-stage downtrend entries.
- **Range chop.** In a sideways market the slope hovers near zero
  and the gate flickers (common rule 6), admitting entries on
  essentially arbitrary bars.
- **Regime mismatch.** The hypothesis assumes dips in uptrends
  revert. In a parabolic rise, RSI crosses below 25/30/35 are rare,
  so the gate may pass often while the strategy trades almost never
  — a high pass rate with near-zero trades is abstention, not skill
  (see "Reading the results" below).

## Filter 2 — ADX14 < 25 (ranging gate)

**Hypothesis.** Mean reversion needs a ranging market. When trend
strength is high, oversold readings tend to continue rather than
revert, so entries are allowed only when trend strength is low.

**Definition.** Wilder's Average Directional Index, period 14:

- True range `TR_t = max(high_t - low_t, |high_t - close_{t-1}|,
  |low_t - close_{t-1}|)`.
- `+DM_t = high_t - high_{t-1}` if that exceeds `low_{t-1} - low_t`
  and is positive, else 0; `-DM_t` symmetrically.
- TR, +DM, and -DM are Wilder-smoothed over 14 bars
  (`smoothed_t = smoothed_{t-1} - smoothed_{t-1}/14 + value_t`,
  seeded from the sum of the first 14 values).
- `+DI = 100 * smoothed(+DM) / smoothed(TR)`,
  `-DI = 100 * smoothed(-DM) / smoothed(TR)`.
- `DX = 100 * |+DI - -DI| / (+DI + -DI)`; ADX is the Wilder-smoothed
  average of DX over 14 bars.
- **Gate passes iff `ADX14_t < 25`** (strictly). ADX exactly 25
  fails: 25 is the conventional lower edge of "trending", so the
  ranging gate excludes it.

**Warm-up.** ADX needs roughly two smoothing stages: ~14 bars before
the first DX and ~14 more before the first ADX, so about 28 bars
(7 hours at 15m) before the gate can pass. Implementations differ
in seeding details; whichever seeding the code uses must be the same
in train and test and the same in the Rust and Pirbaba variants, or
parity comparisons are meaningless.

**What it does not check.** ADX is directionless: ADX < 25 says
"no strong trend", not "trend is up". The gate happily admits
entries in a slow, weak downtrend — exactly the environment where
dips keep dipping gently. It also says nothing about volatility: a
violent, directionless chop passes this gate while failing the ATR
gate below. The two gates are not substitutes.

**Known failure modes.**

- **Double lag.** ADX smooths twice (DI, then DX), so it recognises
  a new trend late and keeps reporting "trending" after the trend
  has ended. Entries are blocked during some genuine ranges and
  admitted at the start of some genuine trends.
- **Threshold arbitrariness.** 25 is convention, not physics. ADX
  24.9 and 25.1 describe nearly identical markets but opposite gate
  states, with no hysteresis to soften the flip.
- **Quiet-market trap.** Persistently low ADX can also mean a dead
  market where RSI crosses are noise and round-trip costs
  (default 15 bps per side) exceed any reversion on offer.

## Filter 3 — ATR14 / close <= 0.004 (volatility gate)

**Hypothesis.** RSI dips during volatility spikes are capitulation
or liquidation events, not orderly oversold readings; entries are
allowed only when per-bar volatility is contained relative to price.

**Definition.**

- True range as in Filter 2. ATR14 is the Wilder-smoothed average
  of TR over 14 bars (`ATR_t = (13 * ATR_{t-1} + TR_t) / 14`,
  seeded with the simple average of the first 14 true ranges).
- Normalised volatility is `ATR14_t / close_t`, using the **same
  bar's close** — the closed signal bar, per common rule 2.
- **Gate passes iff `ATR14_t / close_t <= 0.004`** (inclusive).
  0.004 is 0.4%: the average 15m true range must be at most 0.4%
  of price. Exactly 0.004 passes; anything above fails.

**Warm-up.** 14 true ranges (15 bars including the first bar, which
has no previous close) before the first ATR14. The shortest warm-up
of the three gates, and the only one whose threshold is
scale-free by construction: the ratio means the same thing at any
BTC price level, unlike a raw ATR threshold.

**What it does not check.** Volatility level is not direction and
not trend: a calm, steady downtrend passes this gate bar after bar.
Nor does the gate look at volatility *change* — a market whose ATR
is rising fast but still under 0.4% passes. And because the
denominator is the current close, a sharp price drop mechanically
raises the ratio even if ATR itself is unchanged; that coupling is
intended (the same absolute range matters more at a lower price)
but should be remembered when interpreting blocked entries.

**Known failure modes.**

- **Blocking the bounce.** The deepest RSI oversold readings often
  coincide with volatility spikes; the gate may systematically
  exclude the largest reversions along with the falling knives,
  leaving only small, cost-dominated trades.
- **Calm-before-storm.** Low ATR regimes can precede breakouts. The
  gate admits entries precisely when the market is quiet, with no
  protection if the breakout is downward — the 300 bps stop-loss
  is the only defence, and it is part of contender (b), not of
  this gate.
- **Threshold arbitrariness.** As with ADX 25, 0.004 is a round,
  conventional choice. Whether 0.003 or 0.006 would behave
  differently is untested by Step 5 and must not be inferred from
  Step 5 numbers.

## The three gates side by side

| Property | EMA200 slope | ADX14 ranging | ATR14/close gate |
|---|---|---|---|
| Question it asks | Is the long trend rising? | Is trend strength low? | Is volatility contained? |
| Pass condition | `EMA200_t > EMA200_{t-96}` | `ADX14_t < 25` | `ATR14_t / close_t <= 0.004` |
| Equality | fails (strict `>`) | fails (strict `<`) | passes (inclusive `<=`) |
| Warm-up (bars) | 296 | ~28 | ~15 |
| Sees direction? | Yes (up only) | No | No |
| Sees volatility? | No | No | Yes (level only) |
| Main lag source | 200-bar EMA + 96-bar diff | Double Wilder smoothing | 14-bar Wilder smoothing |

The gates overlap in practice — a calm uptrend passes all three, a
violent downtrend fails all three — so their Step 5 results are
correlated evidence, not three independent experiments. Agreement
among them is weaker evidence than it looks; disagreement is
informative about which market property was doing the work.

## Reading the results

Measured outcomes belong to `docs/RESULTS_STEP5.md`; the placeholders
below mark where coordinator-measured numbers go and must not be
quoted until replaced:

- Gate pass rate (fraction of test bars where each gate was open):
  EMA200 slope measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md, ADX14 < 25
  measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md, ATR gate measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md.
- Entries blocked by each gate relative to unfiltered contender (b):
  measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md.
- Out-of-sample compounded return after costs, per gate:
  measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md.
- Whether any (c) combination passed the Step 5 gate (positive OOS
  compounded return after costs): measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md.

Interpretation rules, whatever those numbers turn out to be:

- **Abstention is not edge.** A gate that blocks most entries will
  usually lose less than (b) in a falling market and gain less in a
  rising one, purely by trading less. Compare against (b) *and*
  against buy-and-hold (d) per fold, and look at trade counts
  before crediting a gate with judgement.
- **Selection is part of the result.** The 36 (c) combinations are
  selected on train windows; the winning gate in a fold is the one
  that looked best on the previous 30 days. A gate that wins train
  windows and then fails test windows has demonstrated regime
  instability, not bad luck to be explained away.
- **One path, one symbol.** Twelve months of BTCUSDT 15m is a single
  market path containing a handful of regime changes. Even a
  passing result would be evidence about this dataset and these
  thresholds, not about regime filters in general, other symbols,
  or the future.
- **Costs decide close calls.** At the default 10 bps fee + 5 bps
  slippage per side, a gate whose benefit is fewer, smaller trades
  can flip sign across the 0/5/10/15/20 bps sensitivity sweep. Any
  gate that only "works" at zero cost does not work.

## Limits, stated plainly

- All three thresholds (96-bar slope window, ADX 25, ATR ratio
  0.004) are conventional round numbers chosen before measurement.
  Step 5 tests these specific gates, not the space of possible
  gates; no conclusion about nearby thresholds is licensed.
- The filters gate entries only. They do not size positions, move
  stops, or exit trades, and Step 5 measures nothing about those
  uses.
- Indicator seeding choices (EMA seed, Wilder initial sums) affect
  early-window values. They are fixed by the definitions above and
  must match across train/test and across the Rust/Pirbaba parity
  variants; a mismatch is a defect, not a parameter.
- Regime labels are descriptive, computed from the same bars the
  strategy trades. A gate passing on bar *t* is a statement about
  the recent past, not a forecast that the regime will persist for
  the life of the trade (up to 96 bars).
- Nothing here authorises live trading, orders, or API keys.
  Execution stays Binance Spot testnet-only, and a passing
  walk-forward result — if one occurs — is still only a measured
  statement about recorded data under stated cost assumptions.
