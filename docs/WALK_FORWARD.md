# Walk-Forward Validation — Design and Methodology

How Trading Bot Expert Step 4 validates the moving-average (MA) crossover
strategy out of sample: what is fitted, on which bars, what is measured,
and what the result does and does not prove.

This document is methodology, not a performance claim. No result in it is
a profit or accuracy guarantee, and no backtest result authorises live
trading. Execution remains Binance Spot **testnet only**, with no API
keys and no orders placed by any backtest; live endpoints stay refused
until a future explicit approval step by the owner.

## Why walk-forward

A single backtest over one period with parameters chosen on that same
period mostly measures how well the parameters memorised that period.
Walk-forward validation reduces that self-deception:

1. Fit (select) parameters on a **train** window.
2. Freeze them.
3. Measure performance on the **next, unseen** window — the out-of-sample
   (OOS) or test window.
4. Roll both windows forward and repeat.

Only the OOS windows count as evidence. Train performance is reported
for diagnosis (for example, to see how much performance decays out of
sample) and must never be quoted as the strategy's result.

Walk-forward does not eliminate overfitting. The grid, the window sizes,
and the selection metric are themselves choices made by a human who may
have seen earlier results. It only guarantees the narrower property
that, within each fold, the parameters were not chosen using that fold's
test bars.

## Dataset

- Symbol and timeframe: BTCUSDT, 15-minute candles.
- Source: Binance public historical archive (`data.binance.vision`),
  spot monthly klines. Provenance, checksums, and download date are in
  `data/MANIFEST.md`.
- File: `data/btcusdt_15m_recorded.csv`
  (`open_time_ms,open,high,low,close,volume`, UTC).
- Period: 2026-09-01 00:00 UTC to 2026-11-30 23:45 UTC — 91 days,
  8,736 candles, no gaps. At 15 minutes there are 96 candles per day.
- This is real recorded market data, not the synthetic Step 3 fixture.
  It is used for backtesting only; it never places orders.
- CI reads this committed file only and needs no live network, so every
  run of the same commit sees byte-identical input.

One symbol over one 91-day period is a narrow sample. It covers whatever
market regime those three months happened to contain and says nothing
about other symbols, timeframes, or regimes. See "Limits" below.

## Fold layout

| Parameter | Value | In candles (15m) |
| --- | --- | --- |
| Train window | 30 days | 2,880 |
| Test (OOS) window | 7 days | 672 |
| Step between folds | 7 days | 672 |

Fold *k* (starting at 0) trains on days `[7k, 7k + 30)` and tests on
days `[7k + 30, 7k + 37)`. Test windows are adjacent and never overlap,
so each OOS bar is counted exactly once. Train windows do overlap
between neighbouring folds, which is normal: each fold's parameters may
use all data available before its test window begins.

With 91 days of data this yields **8 complete folds**:

| Fold | Train days | Test (OOS) days |
| --- | --- | --- |
| 0 | 0–30 | 30–37 |
| 1 | 7–37 | 37–44 |
| 2 | 14–44 | 44–51 |
| 3 | 21–51 | 51–58 |
| 4 | 28–58 | 58–65 |
| 5 | 35–65 | 65–72 |
| 6 | 42–72 | 72–79 |
| 7 | 49–79 | 79–86 |

The final 5 days (days 86–91) cannot form a complete fold under this
layout and are **discarded**, not used as a short ninth test window.
A partial fold would have different statistical weight from the others
and would invite cherry-picking the boundary. If the layout ever
changes, the report must state how many bars were discarded and why.

Total OOS coverage is 8 × 7 = 56 days (5,376 candles). The first 30 days
are never tested on; they exist only to train fold 0.

## Strategy under test

The strategy is the Step 3 MA crossover, unchanged in shape:

- **Long-only.** The position is either long or flat. There is no
  shorting, leverage, or margin.
- Target position: long while the fast MA is above the slow MA, flat
  otherwise.
- **Closed-bar signals.** The MAs for a decision are computed only from
  candles that have already closed.
- **Next-open fills.** A signal produced at the close of bar *t* fills
  at the open of bar *t + 1*, never at bar *t*'s close. Filling at the
  close that produced the signal would assume trading at a price only
  known after the fact — look-ahead.
- **Warm-up is honest.** An MA of length *n* needs *n* closed bars
  before its first value. Bars consumed by warm-up produce no signals.
  At the start of a test window, the MAs may use bars from the end of
  the preceding train window, because a real trader at that moment
  would have those bars; using them is not look-ahead. What is
  forbidden is seeding an indicator with bars from inside or after the
  test window it is about to trade.
- Each fold starts flat (in cash). A position still open at the end of
  a test window is closed for accounting at the window boundary with
  the exit cost applied, so no fold carries an unpriced position into
  the next fold's numbers.

## Parameter grid and selection

Only two parameters are fitted: the fast and slow MA lengths.

- Fast candidates: 5, 9, 12, 21 bars.
- Slow candidates: 21, 30, 50, 100 bars.
- Constraint: fast < slow. The pair (21, 21) is excluded, leaving
  **15 valid combinations**.

Selection rules:

1. **Train only.** For each fold, every grid combination is backtested
   on that fold's train window — with the same costs, fill rules, and
   warm-up rules as the test — and ranked by a single selection metric
   declared before the run (net train return after costs, unless the
   report names a different pre-declared metric). Test bars play no
   part in ranking, tie-breaking, or early stopping.
2. **Deterministic tie-break.** Equal metric values resolve by a fixed
   rule (for example, smaller fast length, then smaller slow length),
   never by whichever combination happens to do better out of sample.
3. **Frozen for the test.** The winning pair trades the whole 7-day
   test window unchanged. No re-fitting, no mid-window parameter
   swaps, no discretionary overrides.
4. **The grid is fixed in advance.** Adding, removing, or re-spacing
   grid points after seeing OOS results, then re-reporting the same
   OOS windows as evidence, is overfitting with extra steps. A changed
   grid needs fresh, unseen data to validate.

Fifteen combinations is a small grid, which limits — but does not
remove — selection bias: the best of 15 train results is still an
optimistic estimate of that pair's true edge, which is exactly why the
test window exists.

## Costs

Default cost model, charged on **every** entry and **every** exit:

| Component | Default |
| --- | --- |
| Fee | 10 bps per side |
| Slippage | 5 bps per side |
| **Total** | **15 bps per side** (≈30 bps per round trip) |

One basis point (bp) is 0.01%. Costs are applied to the fill price
(slippage moves the fill against the trader; the fee is charged on the
traded notional). A zero-cost run is a debugging aid only and must be
labelled as such in the same sentence as any return figure.

These are modelled assumptions, not measured fills. Real fees depend on
account tier and venue policy at trade time; real slippage depends on
order size, spread, and book depth, none of which a candle backtest can
see. The sensitivity sweep below exists because these numbers are
uncertain.

### Cost sensitivity

The full pipeline — train selection *and* OOS measurement — is re-run at
each total cost per side:

```text
0, 5, 10, 15, 20 bps per side
```

Re-running selection at each cost level matters: higher costs should be
allowed to change which parameters win on train (typically favouring
slower, less frequently trading pairs). Merely re-pricing the trades
chosen at 15 bps would answer a different, weaker question. The 0 bps
row is included only to show how much of the result costs consume; it
is never the headline number. The headline is the 15 bps default.

## Out-of-sample metrics

Reported from the 8 test windows only, with folds compounded in order
(each fold's ending equity is the next fold's starting equity):

- **Compounded OOS return** over the 56 test days — the headline.
- **Per-fold OOS return**, all 8 folds shown, including losing ones.
  Deleting a bad fold is falsification, not editing.
- **Selected parameters per fold**, so parameter instability is visible
  rather than averaged away.
- **Trade count, win rate, and profit factor** across OOS trades.
- **Maximum drawdown** of the stitched OOS equity curve.
- **Exposure**: fraction of OOS bars spent long. A strategy that is
  flat most of a falling market will "beat" buy-and-hold by mostly not
  participating; exposure makes that explicit.
- **Buy-and-hold over the same OOS windows** (compounded across the
  same 8 test windows, not the full 91 days), as the baseline. Any
  comparison must use identical windows and state its own cost
  treatment.

Sharpe-style ratios, if reported, must state their annualisation
convention; with 15-minute bars and 56 OOS days, annualised figures
extrapolate far beyond the sample and should be treated as descriptive,
not predictive.

## Measured result so far

A coordinator Python check of this exact design (same data, folds, grid,
fill rules, and 15 bps/side costs) measured, approximately:

- **8 folds, OOS compounded return ≈ −18%** at 15 bps per side.
- **Buy-and-hold over the same OOS windows ≈ −24%.**

Read that plainly: on this dataset the strategy **lost money** out of
sample. It lost less than holding through a falling market, which is
consistent with a long/flat trend filter spending part of the decline in
cash — it is not evidence of a profitable edge, and it must never be
quoted as one. "Beat buy-and-hold" and "made money" are different
claims; only the first is supported here, on this one sample.

These figures are a preliminary cross-check, labelled approximate. The
authoritative numbers are the ones produced by the Rust implementation
and verified in CI on the exact commit; if they differ, the CI numbers
replace these and the difference is investigated, not averaged away.

## Limits — what this does not prove

- **One symbol, one period, one regime.** BTCUSDT over Sep–Nov 2026
  happened to fall over the OOS windows. A long/flat filter looks
  defensive in a decline and will lag in a strong rally and whipsaw in
  a sideways market. None of those cases is tested here.
- **Eight folds is a small sample.** Per-fold results will be noisy;
  the compounded figure has wide uncertainty. No statistical
  significance claim is made.
- **Overlapping train windows** mean folds are not independent
  experiments; neighbouring folds share most of their training data.
- **Selection bias remains.** The grid, window sizes, and metric were
  chosen by humans. Walk-forward protects each fold's test window, not
  the design process around it.
- **Costs are modelled, fills are idealised.** Candle data has no
  spread, depth, partial fills, latency, or outages. Next-open fills
  are a convention, not a guarantee of an achievable price.
- **Archive data is point-in-time as published**, but it is still one
  venue's record. Gaps, duplicates, and timestamp handling follow
  `data/MANIFEST.md`; a different venue's candles would differ slightly.
- **Past simulated performance does not predict future performance** —
  on testnet or anywhere else. This validation gates further research
  (for example, paper trading), never live money.

## Reproducibility checklist

Every reported walk-forward result must state, in the report itself:

1. Dataset file and its SHA-256 (see `data/MANIFEST.md`), date range,
   candle count, and bars discarded by the fold layout.
2. Train/test/step lengths, fold count, and grid — exactly as run.
3. Selection metric and tie-break rule.
4. Fee and slippage per side for the headline number, plus the full
   sensitivity table.
5. Fill rule (next-open), signal rule (closed bars), warm-up handling,
   and end-of-fold position handling.
6. Code version (commit) and where the numbers were produced (CI run),
   so the result can be re-run byte-for-byte on the same input.

A result missing any of these is an anecdote, not a measurement.
