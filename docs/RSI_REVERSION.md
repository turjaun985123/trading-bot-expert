# RSI Mean-Reversion — Definition, Rules, and Grid Rationale

Step 5 contender (b): Wilder RSI mean-reversion on BTCUSDT 15m candles,
long-only, measured by the walk-forward protocol in `docs/STEP5.md` and
`docs/WALK_FORWARD.md`. Contender (c) reuses exactly these entry/exit
rules with an additional regime filter on entries; the filters are
documented with the Step 5 comparison, not here.

This document defines the strategy and explains why its grid has the
shape it does. It makes no profit or accuracy claim. "Oversold" is a
description of recent price movement, not a prediction that price will
rise. Where a measured number belongs, this document carries the
literal placeholder `measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md`; the coordinator fills it
in from the verified run, and until then no result is claimed.
Execution stays Binance Spot testnet-only: no orders, no API keys, live
refused.

## The hypothesis, and how it can fail

The hypothesis is narrow: after a sharp short-term decline (low RSI),
price tends to bounce enough, soon enough, to cover trading costs. The
strategy buys the dip and exits when momentum has normalised, when the
dip turns into something worse (stop-loss), or when the bounce simply
has not happened within a day (max-hold).

The obvious failure mode is equally narrow: in a persistent downtrend,
RSI can cross into oversold, stay there, and price can keep falling.
Buying that cross is catching a falling knife. RSI is bounded at 0, so
it also saturates — a decline twice as severe does not produce an RSI
half as large, and the indicator cannot distinguish "washed out" from
"still collapsing" on its own. That weakness is precisely what the
regime-filter contender (c) tests; contender (b) is the unfiltered
baseline that shows whether the filter earns its complexity.

## Wilder's RSI, defined exactly

RSI is computed from close-to-close changes of closed bars only. For
bar `t` with close `C_t`:

```text
change_t = C_t - C_{t-1}
gain_t   = max(change_t, 0)
loss_t   = max(-change_t, 0)
```

For a period `p`, the first average gain and average loss are the
simple means of the first `p` gains and losses, so the first RSI value
needs `p + 1` closes. Every later bar updates the averages with
Wilder's smoothing (an exponential average with `alpha = 1/p`):

```text
avg_gain = (avg_gain * (p - 1) + gain_t) / p
avg_loss = (avg_loss * (p - 1) + loss_t) / p
RS       = avg_gain / avg_loss
RSI      = 100 - 100 / (1 + RS)
```

Consequences and conventions:

- RSI lies in `[0, 100]`. Equal average gain and loss give RSI 50, the
  midline.
- Edge cases are defined, not left to division by zero: gains with no
  losses give RSI 100; losses with no gains give RSI 0; a perfectly
  flat series (both averages zero) gives RSI 50 by convention.
- This is Wilder's RSI, not Cutler's variant. A simple moving average
  of the last `p` gains/losses (Cutler) produces different values and
  different crossings; the two must never be mixed in one comparison,
  and the Rust/Pirbaba parity check must implement the same one.
- Wilder smoothing has infinite memory: every past bar influences the
  current value, with weight decaying by `(1 - 1/p)` per bar. The seed
  (the first simple mean) therefore matters most for early values and
  fades over time. Early RSI values are seed-sensitive, which is one
  reason warm-up bars produce no signals.
- Warm-up is honest: no RSI value exists before `p + 1` closes, and
  bars without a value (or without a previous value, for crossing
  detection) generate no entry. Indicator state at the start of a test
  window may be seeded from bars before that window — a real trader
  would have those bars — but never from bars inside or after the
  window being traded. That is the same no-look-ahead rule the MA
  baseline follows.

## Entry rule

The position is either long or flat; there is no shorting, leverage,
margin, or pyramiding. While flat, an entry signal fires on the close
of bar `t` when RSI crosses down into the oversold zone:

```text
RSI_{t-1} > entry_threshold   and   RSI_t <= entry_threshold
```

- It is a **cross**, not a level. RSI sitting below the threshold for
  many bars fires once, on the crossing bar. After an exit, a new
  entry needs a fresh cross: RSI must first rise back above the
  threshold and then cross down through it again. This prevents
  re-entering bar after bar into the same decline.
- The signal uses closed bars only and fills at the **next bar's
  open**. The fill price is therefore not the close that produced the
  signal, and in a fast move it can be materially worse.
- While a position is open, further entry crosses are ignored.
- For contender (c), a regime filter may additionally veto the entry.
  The filter gates entries only; it never blocks or delays an exit.

## Exit rules

An open position exits on whichever of these three triggers fires
first. All three are evaluated on closed bars, and the exit fills at
the next bar's open, paying the same per-side costs as the entry.

| Trigger | Condition | Meaning |
| --- | --- | --- |
| RSI recovery | `RSI_t >= exit_threshold` | Momentum has normalised; the mean-reversion thesis has played out. |
| Stop-loss | close `<=` entry fill price × 0.97 (300 bps below entry) | The dip kept falling; the thesis is wrong for this trade. |
| Max-hold | 96 bars held (24 hours at 15m) | No bounce within the thesis horizon; do not let a trade decay into buy-and-hold. |

Details that matter for accounting:

- **The stop is a signal, not a guaranteed price.** It is checked on
  the closed bar and filled at the next open, so the realised loss on
  a stopped trade can exceed 300 bps, before costs, if price gaps or
  keeps falling overnight. Any report that calls 300 bps the "maximum
  loss per trade" is wrong.
- **Max-hold counting is pinned:** if the entry fills at the open of
  bar `e`, that bar is held bar 1; the max-hold exit signal is
  generated at the close of bar `e + 95` (the 96th held bar) and fills
  at the open of bar `e + 96`, unless another trigger fired earlier.
- If several triggers fire on the same bar, the fill is identical; only
  the recorded exit reason differs. Attribution priority is stop-loss,
  then RSI recovery, then max-hold, so reports do not flatter the
  strategy by labelling a stopped trade as a recovery.
- A position still open at the end of a test window is closed for
  accounting at the window boundary with the exit cost applied. No
  fold carries an unpriced position into the next fold.

## The grid and why it has this shape

Three parameters are grid-searched; two are fixed. The searched grid is

```text
period          ∈ {7, 14}
entry threshold ∈ {25, 30, 35}
exit threshold  ∈ {50, 60}
```

for 2 × 3 × 2 = **12 combinations**. Parameters are selected on each
fold's 30-day train window only and frozen for its 7-day test window
(47 folds over the twelve-month recorded dataset; see
`docs/STEP5.md`). Costs are 10 bps fees + 5 bps slippage per side by
default, with a sensitivity sweep at 0 / 5 / 10 / 15 / 20 bps per side.

Rationale per axis:

- **Period 7 vs 14.** 14 is Wilder's original period and the
  conventional default; 7 is the faster alternative. A shorter period
  reacts sooner and crosses thresholds more often — earlier entries,
  but more noise trades paying 15 bps per side. A longer period is
  smoother and later. (The nominal lookback is 7 or 14 bars, but
  Wilder smoothing remembers further back than that, with decaying
  weight.) Two values, a factor of two apart, test responsiveness
  without turning period into a fine-tuning knob.
- **Entry 25 / 30 / 35.** 30 is the conventional oversold line. 25
  demands a deeper washout: fewer entries, each more extreme, with
  more falling-knife risk per entry. 35 enters on shallower dips: more
  trades, more cost drag, less extreme conditions. The axis brackets
  the convention instead of assuming it.
- **Exit 50 vs 60.** 50 is the midline — average gains have caught up
  with average losses, the minimal "normalised" reading. 60 holds for
  a fuller recovery: more of the bounce if it continues, more give-back
  if it stalls, and longer exposure either way. Exits above 60 would
  turn a mean-reversion trade into a momentum hold, which is a
  different strategy and out of scope for this step.

The two fixed parameters are deliberately **not** searched:

- **Stop-loss 300 bps.** At 3% it is an order of magnitude larger than
  the 30 bps round-trip cost at default settings, so it triggers on
  price movement, not on cost noise; and it caps how long a single
  wrong dip-buy can bleed before the max-hold would end it anyway.
- **Max-hold 96 bars.** 24 hours is the stated horizon of the thesis:
  a bounce that has not arrived within a day is not the trade that was
  entered. It also bounds exposure so the strategy cannot silently
  become buy-and-hold through a long decline.

Fixing these two limits the degrees of freedom the train window can
overfit. It does not make them free of human choice: 300 bps and 96
bars are still choices, made before this step's results, and a future
step that changes them after seeing these results must say so and
validate on unseen data. The same applies to the grid itself — 12
combinations (36 with regime filters) re-selected every fold is a real
selection-bias surface, contained by train-only selection and test-only
scoring, not eliminated by them. See `docs/OVERFIT.md`.

## Pass gate and results

The gate is the Step 5 gate, unchanged: this strategy passes only if
its out-of-sample compounded return across the 47 test windows is
**positive after costs** at the default cost level. Zero or negative
is a fail and is reported as negative, in the headline. Beating
buy-and-hold while still losing money is not a pass. Passing is not a
profitability claim; it means this family, with train-selected
parameters, did not lose money after modelled costs on this one
twelve-month BTCUSDT dataset.

Measured values, to be filled by the coordinator from the verified
run:

- OOS compounded return at default costs (10 + 5 bps per side):
  measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md
- Pass/fail verdict against the gate: measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md
- Per-fold OOS returns and the parameters selected on each train
  window: measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md
- Trade count and win/loss breakdown: measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md
- Exit-reason breakdown (RSI recovery / stop-loss / max-hold /
  end-of-window): measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md
- Cost sensitivity at 0 / 5 / 10 / 15 / 20 bps per side:
  measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md
- Buy-and-hold over the same test windows, for comparison:
  measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md

## Limits, stated plainly

- **Oversold can stay oversold.** The entry rule buys weakness; in a
  trending decline that is exactly wrong, repeatedly. The stop and
  max-hold bound each trade, not the sequence of trades.
- **RSI sees closes only.** Intrabar extremes, spread, book depth, and
  volume are invisible to it. Two bars with identical closes and very
  different paths are identical to this strategy.
- **One symbol, one venue, one year.** 35,040 recorded BTCUSDT 15m
  candles (2025-12-01 to 2026-11-30, checksum-verified Binance archive
  data) contain a handful of regimes at most. Nothing measured here
  transfers automatically to other symbols, timeframes, or periods.
- **Modelled costs and fills.** Flat bps fees/slippage and next-open
  fills are conventions, not fill records. Real execution would differ,
  generally for the worse in fast moves — which are exactly the moves
  this strategy trades into.
- **All-in/all-out sizing.** There is no position sizing or risk engine
  in this step; every entry commits the full equity. Drawdown figures
  must be read with that in mind.
- **Nothing here trades.** No orders, no keys, Binance Spot
  testnet-only boundary unchanged, live refused. A passing gate
  authorises nothing except an informed choice about what to name
  next; a failing gate is reported as failing, not relitigated by
  widening the grid or relaxing costs after the fact.
