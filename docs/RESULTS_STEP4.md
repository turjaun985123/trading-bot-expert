# Results — Step 4: Recorded-Data Backtest + Walk-Forward

Measured results for Step 4, and the template every future Step 4 run
must fill in. This document reports what was measured, on what data,
under what cost assumptions — and what those numbers do **not** mean.

**No number in this document is a profit claim, an accuracy claim, or
a prediction.** A backtest describes one strategy's arithmetic on one
historical sample. It does not promise, imply, or estimate future
returns, and it is never approval to trade live. Live trading remains
refused; execution remains Binance Spot testnet-only, with no API keys
and no orders placed by any part of Step 4.

Until GitHub Actions CI is green on the exact commit containing this
document and the code it describes, Step 4 is **unverified**. Written
is not working. The headline figures below come from the coordinator's
independent Python check of the recorded data; the Rust implementation
must reproduce them (within stated rounding) in CI before they are
treated as measured results of this codebase rather than of the check
script.

## The gated configuration

Step 4 evaluates exactly one setup, fixed before results existed:

- **Symbol / timeframe:** `BTCUSDT`, 15m candles.
- **Strategy family:** moving-average crossover over close prices,
  long-only. A bullish cross buys when flat; a bearish cross sells
  when holding. The strategy never shorts.
- **Parameter grid:** fast period in `[5, 9, 12, 21]`, slow period in
  `[21, 30, 50, 100]`, restricted to `fast < slow`. That is 15 valid
  pairs. The grid was fixed in advance; it was not widened or narrowed
  after seeing results.
- **Walk-forward schedule:** train 30 days, test 7 days, step 7 days.
  Parameters are selected on the train window only, then applied
  unchanged to the following test window. Test-window data never
  influences selection for that fold.
- **Costs (default):** fees 10 bps plus slippage 5 bps, charged per
  side — 15 bps total cost per side, 30 bps per round trip.
- **Cost sensitivity:** the same walk-forward is re-run at total cost
  per side of 0, 5, 10, 15, and 20 bps. The 0 bps row exists to show
  how much of the result is cost drag; it is not an achievable cost.
- **No look-ahead:** signals use closed bars only; a cross on closed
  bar *t* fills at bar *t+1*'s open, adjusted adversely by slippage —
  never at bar *t*'s close, the price that produced the signal.
- **Benchmark:** buy-and-hold over the same out-of-sample period,
  reported beside every strategy figure. A strategy number quoted
  without its benchmark is misreporting.

## The data

Real recorded historical market data, replacing Step 3's synthetic
fixture for backtest purposes:

- **File:** `data/btcusdt_15m_recorded.csv`
  (`open_time_ms,open,high,low,close,volume`)
- **Source:** Binance public historical archive, `data.binance.vision`,
  spot monthly klines `BTCUSDT/15m`, downloaded 2026-12-19. Source
  zip checksums verified against Binance `.CHECKSUM` files; see
  `data/MANIFEST.md` for the hashes.
- **Period:** 2026-09-01 00:00 UTC to 2026-11-30 23:45 UTC (91 days).
- **Candles:** 8,736, no gaps (900,000 ms spacing verified).
- **Repo CSV SHA-256:**
  `d0dd4a9c2d6aea780f46fa0901f757aeb9678faa7c20485ba0c973d5c339a6ff`

This archive data is used for backtest and walk-forward only. It is
never used to place orders, and it does not change the testnet-only
execution boundary. CI reads this committed file only; CI never needs
live network.

## Headline measured result (coordinator check)

Out-of-sample walk-forward over the recorded period, default costs
(15 bps total per side), parameters re-selected on each train window:

| Measure | Value |
|---|---|
| Folds | 8 |
| OOS compounded return, strategy | about **−18%** |
| OOS return, buy-and-hold, same period | about **−24%** |
| Cost assumption | 15 bps per side (10 fee + 5 slippage) |

Read this exactly as written: over this one 91-day sample, in a
falling market, the walk-forward strategy **lost money**, and lost
less than holding. Losing less than buy-and-hold in a downtrend is
what a long-only trend filter mechanically does when it sits in cash
part of the time; it is not evidence of an edge, of skill, or of
future performance. In a rising market the same mechanism lags
buy-and-hold by sitting out part of the rise, and whipsaw markets
make it pay costs repeatedly. One sample, one regime, no conclusion
about profitability is available from it — in either direction.

"About" is deliberate. These are the coordinator's Python-check
figures, rounded. The exact figures belong in the tables below, filled
from the CI-verified Rust run on the committed CSV, with the commit
hash recorded. If the Rust run disagrees with the check beyond
rounding, that disagreement is a bug to investigate, not a number to
average away.

## Results template — fill from the verified run

Copy this section per run. Every cell is filled from program output,
never typed from memory or rounded toward a better story. Record the
commit and CI run that produced the numbers; a table without them is
an anecdote.

### Run identification

- Date run (UTC): `____`
- Commit: `____`
- CI run: `____` (must be green on that exact commit)
- Dataset SHA-256: `____` (must match `data/MANIFEST.md`)
- Command / flags: `____`

### Per-fold out-of-sample results (default costs, 15 bps/side)

| Fold | Train window | Test window | Selected fast/slow | Trades | OOS return | Buy-hold return | Max drawdown |
|---|---|---|---|---|---|---|---|
| 1 | | | | | | | |
| 2 | | | | | | | |
| 3 | | | | | | | |
| 4 | | | | | | | |
| 5 | | | | | | | |
| 6 | | | | | | | |
| 7 | | | | | | | |
| 8 | | | | | | | |

Selection frequency across folds (how often each pair won its train
window) goes here: `____`. If the winning pair changes most folds,
say so — unstable selection is itself a result, and usually means the
grid is fitting noise in each train window rather than finding a
durable parameter.

### Aggregate out-of-sample results

| Measure | Strategy | Buy-and-hold |
|---|---|---|
| Compounded OOS return | | |
| Number of trades (all folds) | | n/a |
| Win rate | | n/a |
| Average win / average loss | | n/a |
| Max drawdown (OOS equity curve) | | |
| Time in market (% of OOS bars) | | 100% |
| Total costs paid (bps of equity) | | |

Win rate is reported because readers ask for it, not because it
means much here: with this few trades it has a wide confidence
interval, and a high win rate with larger average losses still loses
money. Expectancy per trade, if quoted, must show its trade count.

### Cost sensitivity

Same folds, same selection rule, only total cost per side varies.
Selection is re-run per cost level or held fixed — state which:
`____`.

| Total cost per side | OOS compounded return | Trades | Max drawdown |
|---|---|---|---|
| 0 bps | | | |
| 5 bps | | | |
| 10 bps | | | |
| 15 bps (default) | | | |
| 20 bps | | | |

The gap between the 0 bps and 15 bps rows is the cost drag. If the
strategy only "works" at costs below what a real account pays, it
does not work. Slippage in live markets is also not a fixed 5 bps:
it varies with volatility, size, and venue, and gaps through the
next open are not modelled beyond the fixed charge.

## Honest limits of this result

1. **One sample, one regime.** 91 days of one symbol in one falling
   market. Nothing here generalises to other periods, symbols, or
   market conditions. A different quarter can flip the sign.
2. **Few folds, few trades.** 8 test folds of 7 days each is a small
   sample. Fold returns are not independent observations of a stable
   process, and aggregate statistics over them carry wide uncertainty
   that this template does not hide behind extra decimal places.
3. **Selection is still selection.** Walk-forward removes the crudest
   look-ahead, but the grid, the schedule, the symbol, and the
   timeframe were all chosen by humans who know MA crossover is a
   known strategy. Trying many strategy families and reporting the
   best walk-forward would reintroduce the bias this design avoids;
   Step 4 tests one family, once, and reports it as measured.
4. **Costs are modelled, not measured.** Fixed bps per side, fills at
   next open plus slippage. No order-book depth, no partial fills, no
   funding, no taxes, no exchange outages, no latency beyond one bar.
   Real fills would differ, usually for the worse.
5. **Recorded data is not a live feed.** Archive klines are clean and
   complete. A live system sees delayed, dropped, and revised data,
   and testnet prices differ from live prices. None of that is tested
   here, and no order of any kind was placed.
6. **Long-only in a downtrend flatters the comparison.** Sitting in
   cash during part of a fall mechanically beats holding. The same
   rules in a sustained rise lag, and in sideways chop they bleed
   costs. The benchmark comparison must always state the regime.
7. **No risk conclusion.** Max drawdown over 8 weeks says little
   about tail risk. Position sizing, leverage, and liquidation are
   out of scope and unmodelled; nothing here sizes a real position.
8. **Unverified until CI is green.** Per the project rule, these
   numbers are claims about a check script until the Rust code
   reproduces them in CI on the exact commit, and the Pirbaba variant
   matches where parity is required.

## How to quote these results

Allowed: "On recorded BTCUSDT 15m data, Sep–Nov 2026, an 8-fold
walk-forward MA crossover (train 30d / test 7d, grid fast
[5,9,12,21] / slow [21,30,50,100], 15 bps/side costs) compounded
about −18% out of sample versus about −24% for buy-and-hold over the
same period."

Not allowed: any version that drops the period, the costs, the
benchmark, or the negative sign; any annualisation of an 8-week
sample; any "accuracy", "win-rate edge", or projected-return phrasing;
any suggestion that this result supports live trading. If a summary
cannot fit the qualifiers, it cannot carry the number.
