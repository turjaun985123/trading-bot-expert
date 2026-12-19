# Fee and Slippage Sensitivity

Step 4 asks a narrow question of the walk-forward backtest: how much of
the measured result survives when trading costs are assumed to be
cheaper or more expensive than the default? This document defines the
sensitivity sweep, how to read its table, and what the table cannot
prove. It makes no profit or accuracy claim.

## The setup being stressed

The sensitivity sweep re-runs the Step 4 walk-forward configuration:

- Recorded BTCUSDT 15-minute candles, September–November 2026
  (8,736 candles), from the public Binance archive
  (`data/btcusdt_15m_recorded.csv`). Backtests place no orders, need no
  API keys, and never touch a live endpoint; execution elsewhere in
  this project remains Binance Spot testnet only.
- Walk-forward folds: train 30 days, test 7 days, step 7 days,
  giving 8 out-of-sample (OOS) folds over this dataset.
- Strategy: long-only moving-average crossover. The fast/slow grid is
  fast in {5, 9, 12, 21} and slow in {21, 30, 50, 100}, with
  fast < slow (15 combinations). Parameters are selected on the
  training window only; the following test window is never used for
  selection.
- No look-ahead: a signal is computed from a closed bar and fills at
  the next bar's open, adjusted adversely by modelled slippage.
- Default costs: 10 bps fee plus 5 bps slippage per side, i.e.
  15 bps total cost per side. One basis point (bp) is 0.01%, so
  15 bps is 0.15% of trade notional on entry and again on exit.

"Per side" is the phrase to keep hold of. A round trip (buy, then
later sell) pays the per-side cost twice, so at the default a round
trip starts roughly 30 bps (0.30%) behind before price movement helps
or hurts. A strategy whose average favourable move per trade is
smaller than its round-trip cost cannot break even, however often it
is "right".

## What the sweep varies

The sweep varies one number: **total cost per side**, at
0, 5, 10, 15, and 20 bps. Everything else — data, fold boundaries,
grid, signal rule, fill rule — is held fixed.

| Total cost per side | Meaning of the row |
| --- | --- |
| 0 bps | Gross result. A debugging upper bound, never achievable. |
| 5 bps | Optimistic costs: cheap fees and negligible slippage. |
| 10 bps | Below-default costs. |
| 15 bps | The default assumption (10 bps fee + 5 bps slippage). |
| 20 bps | Stress case: costs a third higher than default. |

The sweep is expressed in total cost rather than separate fee and
slippage columns because, to first order, only the sum matters: a
10 bps fee with 5 bps slippage and a 5 bps fee with 10 bps slippage
drag on returns almost identically. "Almost" because the two are
applied slightly differently — a fee is charged on notional, while
slippage moves the fill price, which also changes the notional the
next fee is computed on. That second-order difference is far smaller
than the uncertainty in either assumption, so collapsing them into
one axis is honest simplification, not lost information. What the
collapse does hide is *which* assumption is wrong if reality differs:
if actual fees are known but slippage is not, read the row whose
total matches known fees plus your best slippage estimate.

Two reading rules follow from the design:

1. **The 0 bps row is not a result.** It exists to show how much of
   the outcome is price movement and how much is cost drag. Quoting
   it without the word "gross" (or "zero-cost") in the same sentence
   is misreporting, per `docs/BACKTEST_HONESTY.md`.
2. **Rows are scenarios, not forecasts.** No row is "the" expected
   cost. The default 15 bps is an assumption for arithmetic, not a
   claim about any venue's current fee schedule or about the slippage
   a real order would have received.

## Fixed signals versus re-selection

There are two legitimate ways to run a cost sweep, and they answer
different questions:

- **Fixed parameters/signals:** select parameters once (on train, at
  default costs), then replay the identical trades at each cost
  level. Differences between rows are pure cost drag.
- **Re-selection per row:** repeat the whole walk-forward at each
  cost level, so train-window selection itself sees that row's costs.
  Differences between rows mix cost drag with different parameter
  choices and possibly different trade counts.

Either is defensible; confusing them is not. When reading a table,
check the trade count (and selected parameters, if shown) per row:
if they change across rows, the sweep re-selected, and a row that
improves as costs rise is showing selection noise, not cheaper
trading. If they are identical, the sweep is a pure drag curve and
returns should worsen monotonically as cost increases. Any report of
this table must state which variant produced it.

## How to read the table

Each row reports the OOS outcome at that cost level, compounded
across the 8 test folds, alongside the usual companions (trade count,
win rate, max drawdown, and a buy-and-hold comparison over the same
OOS periods). Read it in this order:

1. **Start at the default row (15 bps).** That is the headline
   measured result. On this dataset the coordinator's check measured
   OOS compounded return of about **-18%** at 15 bps per side,
   against about **-24%** for buy-and-hold over the same periods.
   That is a loss, smaller than holding through a falling market.
   It is not evidence of a profitable strategy: cash returned 0%
   and beat both, and a long-only strategy that is often out of the
   market will mechanically lose less than buy-and-hold in a
   downtrend without predicting anything.
2. **Read the slope, not just the levels.** The drop in return from
   one row to the next measures cost exposure, which is driven by
   turnover: roughly, each round trip costs about twice the per-side
   rate, so total drag scales with the number of round trips. A
   steep slope means many trades each paying the toll — the result
   is fragile to cost assumptions. A shallow slope means few trades;
   costs are not the binding problem, for better or worse.
3. **Find the break-even cost, if one exists in range.** The cost
   level where the OOS return crosses zero (interpolating between
   rows) is the maximum per-side cost the measured trades could have
   borne. If even the 0 bps row is negative, there is no break-even:
   the signals themselves lost money before costs, and no fee
   discount fixes that. If break-even sits below plausible real
   costs, the strategy as measured is not viable at those costs,
   whatever the gross row says.
4. **Compare against buy-and-hold at matching assumptions.**
   Buy-and-hold pays costs once in and once out, so its cost drag is
   tiny and roughly constant across rows; the strategy pays per
   round trip. Beating buy-and-hold only in the cheap rows means the
   apparent edge is smaller than the cost uncertainty. Also check
   whether the buy-and-hold figure is shown gross or net of its one
   round trip, and whether it covers exactly the OOS test windows or
   the full dataset — the comparison is only meaningful on identical
   periods.
5. **Watch the risk columns move.** Max drawdown generally deepens as
   costs rise, because every exit and re-entry in a falling market
   pays the toll again. Win rate can also shift if marginal trades
   flip from small wins to small losses. A row whose return holds up
   only because drawdown ballooned is not the same result at a
   different price.

What not to do with the table: pick the best-looking row and report
it as the result. Choosing the cost assumption after seeing outcomes
is the same overfitting the walk-forward design exists to prevent,
moved from parameters to assumptions. The default row is chosen in
advance; the other rows bound how wrong that choice could be.

## Worked intuition

Suppose the OOS folds contain N round trips. Moving from 15 to
20 bps per side adds about 10 bps of drag per round trip
(5 bps on each of two sides), so the return falls by roughly
N × 0.10%, slightly less after compounding on a shrinking equity
base. Conversely, the gap between the 0 bps and 15 bps rows is
approximately N × 0.30%. If that gap is large relative to the gross
return, turnover — not signal quality — is deciding the outcome,
and reducing trade frequency would matter more than tuning the
moving-average periods. These are approximations for reading the
table, not substitutes for the simulated numbers in it.

## Limits of this analysis

- **Fixed-bps slippage is crude.** Real slippage depends on order
  size, book depth, volatility, and latency; it is worst exactly
  when markets move fast, which is when crossover signals fire. A
  constant 5 bps (or any constant) understates tail costs. Spread
  is not modelled separately; the slippage term stands in for it.
- **Fees are assumed, not quoted.** Actual fees depend on venue,
  account tier, maker/taker mix, and promotions, and they change.
  This project deliberately does not hard-code a venue's current
  schedule as if it were permanent.
- **One dataset, one regime.** Three months of one symbol at one
  timeframe, 8 OOS folds, in a period when buy-and-hold lost about
  a quarter of its value. Sensitivity to costs within this sample
  says nothing about sensitivity to a different market regime, and
  8 folds is a small sample: one fold can dominate the compounded
  figure.
- **Selection effects remain.** Fifteen parameter combinations were
  tried per fold; the winner on train is partly the luckiest, not
  only the best. Walk-forward keeps test data honest, but it does
  not make the selected parameters true.
- **Unmodelled frictions:** partial fills, minimum notional and lot
  sizes, order rejection, downtime, funding (not applicable to spot,
  but relevant if this ever leaves spot), taxes, and the market
  impact of the strategy's own orders. All of them make real
  outcomes worse than the table, none better.
- **End-of-window marking:** a position open at a fold's end is
  marked at the last price without paying exit costs, slightly
  flattering every row.

## Reporting checklist

Any use of this sensitivity table must state, alongside the numbers:

- [ ] Dataset and range (recorded BTCUSDT 15m, Sep–Nov 2026,
      8,736 candles) and fold scheme (30d train / 7d test / 7d step,
      8 OOS folds).
- [ ] Which sweep variant: fixed signals or re-selection per row.
- [ ] The default row (15 bps/side = 10 fee + 5 slippage) identified
      as the headline; the 0 bps row labelled gross if shown at all.
- [ ] Buy-and-hold basis: same OOS periods, gross or net.
- [ ] The honest sentence: measured OOS result at default costs was
      a loss of about 18%, versus about 24% for buy-and-hold; no
      profit or accuracy claim follows from it.

Costs are where backtests go to flatter themselves. This sweep exists
so that flattery has nowhere to hide: if a result only survives at
costs nobody can actually trade at, the table says so in plain rows.
