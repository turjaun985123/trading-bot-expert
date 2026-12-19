# Strategies — Exact Definitions (Step 5)

The four things compared in Step 5, defined exactly enough that two
implementations of this document produce the same trades on the same
data: (a) MA crossover, (b) RSI mean-reversion, (c) RSI mean-reversion
with a regime filter, and (d) buy-and-hold as the benchmark.

This document defines rules. It claims nothing about whether any of
them works. A strategy **passes** the Step 5 gate only if its
out-of-sample (OOS) compounded return is positive after costs;
negative results are reported as negative, in those words. No result
here or elsewhere in this repository is a profit or accuracy claim,
and no backtest authorises live trading. Execution remains Binance
Spot **testnet only**: no orders are placed by any backtest, no API
keys are used, and live endpoints stay refused until a future explicit
approval step by the owner.

Companions: `docs/WALK_FORWARD.md` (validation methodology),
`docs/BACKTEST_HONESTY.md` (no look-ahead, costs stated, losing runs
reported), `docs/OVERFIT.md` (why in-sample numbers mislead),
`docs/RECORDED_DATA.md` and `data/MANIFEST.md` (data provenance).

## Common conventions (all four)

These apply to every strategy below unless a strategy's own section
says otherwise. Where this document and an implementation disagree,
that is a bug in one of them, not a matter of interpretation.

- **Market and data.** BTCUSDT, 15-minute candles, recorded data from
  the Binance public archive, checksum-verified: 2025-12-01 through
  2026-11-30, 35,040 candles (365 days × 96 candles/day). Backtesting
  only; the data never places orders.
- **Long-only, fully in or fully out.** The position is either long
  (100% of equity in BTC) or flat (100% in cash). No shorting, no
  leverage, no margin, no partial position sizing, no pyramiding: a
  second entry signal while already long does nothing.
- **Closed-bar signal, next-open fill.** Every indicator value used
  for a decision at bar *t* is computed from bars up to and including
  the **close** of bar *t*. The resulting order fills at the **open**
  of bar *t+1*, never at bar *t*'s close. Nothing inside bar *t+1*
  (its high, low, or close) may influence whether that fill happens.
  This is the no-look-ahead rule; it applies to entries, exits,
  stop-losses, and regime checks alike.
- **Costs.** Default: 10 bps fees + 5 bps slippage **per side**, i.e.
  15 bps charged on entry and 15 bps on exit (a round trip costs
  30 bps before any price movement). Sensitivity is reported at total
  cost per side of 0 / 5 / 10 / 15 / 20 bps. The 0 bps line exists to
  show how much of a result is cost drag; it is not an achievable
  trading condition and must never be quoted as the result.
- **Cash earns nothing.** While flat, equity is unchanged (no interest,
  no stablecoin yield). While long, equity tracks price minus costs.
- **Warm-up.** An indicator that has not yet seen enough bars has no
  value, and a strategy with no indicator value takes no position.
  Warm-up bars are never back-filled with partial-window values.
  Within a walk-forward fold, indicators may warm up on the train
  window's bars so the test window starts with defined values;
  parameters, however, are selected on train bars only (below).
- **End of window.** A position still open at the end of a test window
  is closed at that window's final bar close for accounting, with the
  exit cost charged, so folds compound cleanly. This forced close is
  bookkeeping, not a signal, and is reported as such.

## Validation frame (how the four are compared)

- **Walk-forward:** train 30 days (2,880 bars), test 7 days (672
  bars), step 7 days, giving **47 folds** over the 12-month dataset.
  Test windows are adjacent and non-overlapping; each OOS bar is
  counted exactly once.
- **Parameter selection on train only.** For each fold, every
  parameter combination in a strategy's grid is run on the train
  window, the best combination by train performance is frozen, and
  that single combination is run once on the following test window.
  Test bars never influence which parameters are chosen for their own
  fold. The grid sizes below are therefore also counts of chances to
  pick a lucky winner per fold — see `docs/OVERFIT.md`.
- **Compounding.** Each fold's OOS return compounds onto the previous
  folds'. The headline number for a strategy is that compounded OOS
  return after costs, next to buy-and-hold over the same OOS span.
- **Pass gate.** Positive compounded OOS return after costs, or it
  does not pass. "Lost less than buy-and-hold" is not passing.
  "Positive before costs" is not passing. There is no partial credit.

## (a) MA crossover

The Step 3/4 strategy, unchanged in shape, now one contender among
several instead of the only one.

- **Indicators.** Two simple moving averages (SMAs — unweighted means)
  of closing prices: a fast SMA of period `fast` and a slow SMA of
  period `slow`, each evaluated at bar close.
- **Grid.** `fast` ∈ [5, 9, 12, 21], `slow` ∈ [21, 30, 50, 100],
  keeping only pairs with `fast < slow`: **15 combinations**
  (the pair 21/21 is excluded).
- **Entry.** While flat: if at the close of bar *t* the fast SMA is
  strictly above the slow SMA (`fast > slow`), buy at the open of
  bar *t+1*. This is a state rule, not a crossing event: if the fold's
  test window begins with `fast > slow` already true, the strategy
  enters at the first test bar's open rather than waiting for a fresh
  cross.
- **Exit.** While long: if at the close of bar *t* the fast SMA is
  less than or equal to the slow SMA (`fast <= slow`), sell at the
  open of bar *t+1*. Equality exits; there is no dead band and no
  confirmation bar.
- **Nothing else.** No stop-loss, no take-profit, no maximum hold, no
  volatility filter. If `fast` stays above `slow` for a month, the
  position stays open for a month, through any drawdown.
- **Character, stated plainly.** A trend-following rule that is
  mechanically late at both ends: it buys after price has already
  risen enough to pull the fast average up, and sells after price has
  already fallen. In a sustained decline it tends to sit in cash and
  lose less than buy-and-hold; in a choppy sideways market it tends
  to whipsaw — repeated small losses plus 30 bps of round-trip costs
  each. Neither behaviour is evidence of an edge.

## (b) RSI mean-reversion

The opposite temperament to (a): buy after a sharp fall, on the
assumption — unproven, and exactly what the walk-forward tests — that
price partially retraces.

- **Indicator.** Wilder's RSI of closing prices. Gains and losses are
  Wilder-smoothed (each new average is
  `prev + (new − prev) / period`), seeded from the first `period`
  changes. RSI is undefined until seeded; no trades before that.
- **Grid.** Period ∈ [7, 14]; entry threshold ∈ [25, 30, 35]; exit
  threshold ∈ [50, 60]: 2 × 3 × 2 = **12 combinations**. The
  stop-loss and maximum hold below are fixed constants, not grid
  dimensions.
- **Entry.** While flat: if RSI at the close of bar *t−1* was at or
  above the entry threshold and RSI at the close of bar *t* is
  strictly below it — a downward **crossing** of the threshold — buy
  at the open of bar *t+1*. Unlike (a), this is an event rule: RSI
  merely sitting below the threshold does not trigger entry, and if
  a test window opens with RSI already below the threshold, the
  strategy stays flat until RSI first recovers to at-or-above the
  threshold and crosses down again. One entry per crossing; no
  averaging down if price keeps falling after entry.
- **Exit — first of three triggers wins.** While long, sell at the
  open of the bar after the first bar whose close satisfies any of:
  1. **Recovery:** RSI at or above the exit threshold (`RSI >= exit`).
  2. **Stop-loss:** the bar's close is at or below the entry fill
     price minus 300 bps (3.00%): `close <= entry_price × 0.97`.
     The stop is evaluated on closes only and fills at the next
     open, so the realised loss can exceed 300 bps if price gaps or
     keeps falling overnight — it is a decision rule, not a
     guaranteed maximum loss. Intrabar lows do not trigger it.
  3. **Maximum hold:** the position has been held for 96 bars
     (24 hours of 15-minute bars) counting from the entry fill bar.
     Mean-reversion that has not reverted in a day is treated as a
     wrong thesis, not a longer investment.
- **Re-entry.** After any exit, the strategy is flat and the entry
  rule applies from scratch: a fresh downward crossing is required.
  In particular, exiting via stop-loss while RSI is still below the
  entry threshold does not immediately re-enter.
- **Character, stated plainly.** This rule buys into falling markets
  by construction. In a genuine downtrend, "oversold" can stay
  oversold or get more so; the stop-loss and max-hold exist because
  that failure mode is expected, not exceptional. Win rate alone
  says nothing here: many small recoveries can be outweighed by a
  few full stop-losses plus costs.

## (c) RSI mean-reversion + regime filter

Strategy (b) with one additional gate on entry: the same 12 RSI
combinations crossed with one of three regime filters, 12 × 3 =
**36 combinations**. The filter is part of the grid, so each fold's
train window also chooses *which* filter (if the family is selected
at all) — that extra choice is extra overfitting surface and is
counted as such.

- **What the filter does.** It gates **entries only**. An entry
  crossing from (b) is taken only if the regime condition also holds
  at the close of the signal bar *t*; otherwise the signal is
  discarded, not deferred — a later entry still needs a fresh RSI
  crossing on a bar where the regime condition holds. The filter
  never forces an exit: once long, only (b)'s three exit triggers
  apply, even if the regime turns hostile mid-trade.
- **Filter 1 — EMA200 slope up.** An exponential moving average of
  closes with period 200 (smoothing factor `2 / (200 + 1)`, seeded
  from the first close, undefined for trading purposes until 200
  bars have been seen). Condition: `EMA200[t] > EMA200[t−96]` — the
  200-bar trend measure is higher than it was 96 bars (24 hours)
  ago. Intent: only buy dips inside a rising longer-term trend.
- **Filter 2 — ADX14 ranging.** Wilder's Average Directional Index
  with period 14. Condition: `ADX14 < 25`, Wilder's conventional
  boundary below which the market is classified as ranging rather
  than trending. Intent: only fade moves when no strong trend —
  including a strong downtrend — is in force. ADX is undefined until
  its Wilder smoothing has seeded (it needs roughly two period-lengths
  of bars); no entries before that.
- **Filter 3 — ATR volatility gate.** Wilder's Average True Range
  with period 14, normalised by price. Condition:
  `ATR14 / close <= 0.004` — average true range no more than 0.4% of
  price per 15-minute bar. Intent: stay out when bar-to-bar movement
  is violent enough that a 300 bps stop is inside normal noise.
- **Everything else is (b), verbatim:** same crossing entry, same
  three exits (RSI recovery, 300 bps close-based stop, 96-bar max
  hold), same next-open fills, same costs.
- **Character, stated plainly.** A filter can only remove trades. If
  it removes mostly losing trades, results improve; if it removes
  mostly winning ones, or so many trades that the remainder is a
  handful of coin flips, results get worse or meaningless. With 36
  combinations chosen per fold on 30 train days, an apparently good
  OOS number for (c) deserves *more* suspicion than one for (b), not
  less, until it survives data beyond this dataset.

## (d) Buy-and-hold benchmark

Not a strategy candidate — the yardstick the other three must be read
against.

- **Rule.** Buy at the open of the first bar of each test window,
  hold through the window, close at the final bar's close for
  accounting. Entry and exit costs are charged at the same per-side
  rate as the strategies, so the comparison is cost-fair; sensitivity
  lines apply to the benchmark too.
- **No parameters.** Nothing is selected on the train window. It
  cannot overfit, which is precisely why beating it in-sample proves
  nothing and losing to it out-of-sample is informative.
- **Reading it.** Buy-and-hold over the OOS span is simply what the
  market did while the strategies were allowed to trade. A strategy
  that is flat half the time in a falling market will usually "beat"
  it while still losing money. The pass gate does not care: positive
  after costs, or not passed.

## Results (filled by the coordinator from measured runs)

No number belongs in this section until it comes from an actual
walk-forward run over the dataset above. Until then every cell stays
a placeholder; a placeholder is honest, an invented number is not.

| Strategy | Grid size | OOS compounded return (15 bps/side) | vs buy-and-hold | Pass gate |
| --- | --- | --- | --- | --- |
| (a) MA crossover | 15 | measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md | measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md | measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md |
| (b) RSI reversion | 12 | measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md | measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md | measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md |
| (c) RSI + regime | 36 | measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md | measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md | measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md |
| (d) Buy-and-hold | — | measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md | — | — |

Cost sensitivity (0 / 5 / 10 / 15 / 20 bps per side), per-fold
breakdown, trade counts, and time-in-market are likewise
measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md and belong in the Step 5 results document,
not estimated here.

## Limits

- **One symbol, one year, one timeframe.** BTCUSDT 15m over
  2025-12-01..2026-11-30 contains whatever regimes that year
  contained. Nothing measured here transfers by assertion to other
  symbols, timeframes, or years.
- **Grids are human choices.** The parameter ranges, window sizes,
  thresholds, and the pass gate itself were chosen by people who had
  seen Step 3/4 results. Walk-forward guarantees only that, within
  each fold, test bars did not choose their own parameters.
- **Costs are modelled, not observed.** 10 bps fees + 5 bps slippage
  per side is an assumption. Real fills can be worse (thin books,
  fast moves, partial fills) and the sensitivity sweep only spans
  the stated 0–20 bps range. Funding, borrow, taxes, and exchange
  outages are not modelled; long-only spot has no funding, but the
  rest are real-world frictions a backtest ignores.
- **Close-based stops fill late by design.** The 300 bps stop checks
  closes and fills at the next open. Realised losses beyond 300 bps
  are expected behaviour of this definition, not a bug.
- **Survivorship of the question.** These four contenders were chosen
  because they are simple and well-known, not because evidence
  favours them. A negative result refutes these rules on this data;
  it does not prove no strategy works, just as a positive result
  would not prove this one will keep working.
- **No live implication.** Whatever the measured outcome, execution
  stays Binance Spot testnet-only, with no orders and no keys, until
  a future explicit approval step by the owner. A passed gate earns
  further scrutiny, not real money.
