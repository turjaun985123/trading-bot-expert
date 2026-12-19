# Recorded Data Provenance

Where the Step 4 recorded BTCUSDT 15m dataset came from, how its integrity
is verified, and what results computed over it can and cannot claim.

The machine-readable summary lives in `data/MANIFEST.md` next to the data.
This document is the human explanation behind that manifest. If the two ever
disagree, the manifest and the committed CSV bytes are authoritative and this
document is wrong; fix it in the same change that updates the data.

## The short version

`data/btcusdt_15m_recorded.csv` is **real recorded historical market data**:
8,736 BTCUSDT 15-minute spot candles covering 2026-09-01 00:00 UTC through
2026-11-30 23:45 UTC (91 days), taken from Binance's public historical
archive at `data.binance.vision` and committed to the repo on 2026-12-19.

It replaces — for backtest and walk-forward purposes only — the Step 3
synthetic fixture described in `docs/FIXTURE.md`. That fixture remains what
it always was: locally generated, testnet-shaped, and labelled synthetic
wherever it is used. The two datasets must never be confused:

| Dataset | Origin | What results over it prove |
| --- | --- | --- |
| `parity/btcusdt_15m_fixture.json` | Generated locally, 2026-12-19 | Plumbing: parsing, storage, replay, parity |
| `data/btcusdt_15m_recorded.csv` | Binance public archive, recorded trades | Measured behaviour on one real historical period |

Nothing about the recorded dataset changes the execution scope. Execution
remains Binance Spot **testnet only**, with **no API keys and no orders**,
and live endpoints refused. Archive data is read-only input to backtests; it
is never used to place, simulate placing, or route an order anywhere.

## Source

- **Publisher:** Binance public historical data archive,
  `data.binance.vision`.
- **Dataset:** spot monthly klines, symbol `BTCUSDT`, interval `15m`.
- **Files downloaded:** one zip per calendar month:
  - `BTCUSDT-15m-2026-09.zip`
  - `BTCUSDT-15m-2026-10.zip`
  - `BTCUSDT-15m-2026-11.zip`
- **Downloaded:** 2026-12-19.

The archive was chosen because the Step 3 attempt to fetch recorded candles
from `testnet.binance.vision` returned HTTP 451 from the build VM (see
`docs/FETCH_TROUBLESHOOTING.md`). The public archive is the recorded source
that was actually reachable and verifiable; the alternative — inventing
candles and calling them recorded — was rejected in Step 3 and remains
rejected.

Note what the archive is: history of the **live** Binance spot market. That
is the correct input for measuring how a strategy would have behaved on real
prices, and it does not authorise anything live. Reading public history and
trading on a live endpoint are different acts; this project does only the
first, and execution stays testnet-only.

## Checksums

Integrity is anchored at two levels: the publisher's checksums for the
source zips, and a repo checksum for the derived CSV.

### Source zips (publisher-verified)

Binance publishes a `.CHECKSUM` file beside each archive zip. The SHA-256
of each downloaded zip was verified against its `.CHECKSUM` file at download
time:

| File | SHA-256 |
| --- | --- |
| `BTCUSDT-15m-2026-09.zip` | `0d452e884c1bdd20bbb414b8feab30753e8e9ebef3e8c821d8a54eef48859cd0` |
| `BTCUSDT-15m-2026-10.zip` | `c361adf2edd04bd8231226c4bbc0db2b4eed7bd9de7ff17db07f275bc8c49846` |
| `BTCUSDT-15m-2026-11.zip` | `627eae59704122637b3432f382a61f07aa1179a5fe84a10c8934911193523907` |

### Repo CSV (derived file)

The committed CSV is a derived file (see "Transformation" below), so it has
its own checksum, recorded in `data/MANIFEST.md`:

```text
d0dd4a9c2d6aea780f46fa0901f757aeb9678faa7c20485ba0c973d5c339a6ff
```

Anyone can confirm the committed bytes have not changed since the manifest
was written:

```sh
sha256sum data/btcusdt_15m_recorded.csv
```

The output must match the hash above exactly. A mismatch means the dataset
changed; every measured result that cites this dataset must then be
re-measured, not carried over.

## Transformation

The archive CSVs contain more columns than this project consumes, and their
timestamps are in microseconds. The repo file keeps exactly the fields the
candle store uses, in the project's canonical column order:

```text
open_time_ms,open,high,low,close,volume
```

- `open_time_ms` — candle open time, Unix epoch **milliseconds**, converted
  from the archive's microsecond timestamps.
- `open`, `high`, `low`, `close` — prices in USDT, as recorded.
- `volume` — base-asset (BTC) volume, as recorded.

The three monthly files were concatenated in chronological order. No
candles were added, removed, interpolated, or adjusted; no prices were
rounded beyond the precision already present in the archive. The first and
last rows of the committed file are:

```text
1788220800000,78581.30,78796.51,78562.00,78754.74,140.45653000
1796082300000,59769.99,59769.99,59589.47,59612.76,152.95205000
```

## Integrity checks

The dataset was verified structurally, not just by checksum:

- **Count:** 8,736 candles = 91 days × 96 candles per day, exactly the
  expected count for Sep–Nov 2026 at 15m. The file has 8,737 lines
  including the header.
- **Coverage:** first open time 2026-09-01 00:00 UTC, last open time
  2026-11-30 23:45 UTC. The final candle closes at 2026-12-01 00:00 UTC,
  so the three calendar months are covered completely, with no partial
  month at either end.
- **Spacing:** consecutive open times differ by exactly 900,000 ms
  throughout — no gaps, no duplicates, no out-of-order rows.
- **Checksum:** the committed CSV hash matches `data/MANIFEST.md` (above),
  and each source zip matched its publisher `.CHECKSUM` file.

CI uses the committed file only. CI never downloads from
`data.binance.vision` or anywhere else: same bytes in, same results out, on
every OS, with no network. Re-downloading is a deliberate, manual act that
must update the manifest, this document, and every cited result together.

## How Step 4 uses it

Step 4 runs a walk-forward evaluation over this dataset: train 30 days,
test 7 days, step 7 days, selecting MA fast/slow parameters from the grid
fast ∈ {5, 9, 12, 21}, slow ∈ {21, 30, 50, 100}, fast < slow, on the train
window only, then measuring out-of-sample (OOS) performance on the following
test window. Signals are computed on closed bars and filled at the next
candle's open (no look-ahead), long-only, with fees of 10 bps plus slippage
of 5 bps per side by default and a sensitivity sweep over total cost per
side of 0/5/10/15/20 bps.

The coordinator's independent Python check of that procedure over this
dataset measured, across 8 folds, an OOS compounded return of about **−18%**
at 15 bps per side, against about **−24%** for buy-and-hold over the same
OOS windows. Both numbers are negative. The strategy lost less than holding
in a falling market; it did not make money, and nothing in this document or
the Step 4 results should be read as a profit or accuracy claim. These are
measured results on one historical period, reported because they are what
the data says, not because they flatter the strategy.

## Limits — read before citing any number

- **One symbol, one period, one regime.** BTCUSDT fell from roughly
  78,600 USDT to roughly 59,600 USDT across the dataset. A long-only
  trend-following rule measured in a sustained downtrend mostly measures
  how much of the fall it avoided. It says little about ranging or rising
  markets, other symbols, or other timeframes.
- **In-sample selection is contained, not eliminated.** Parameters are
  chosen on train windows only, which is the correct walk-forward
  discipline, but the grid itself, the window sizes, and the choice of this
  dataset were all made by humans who could see the period. OOS here means
  "not used for parameter selection", not "guaranteed to generalise".
- **Costs are modelled, not observed.** Fees and slippage are flat bps
  assumptions (default 10 + 5 per side). Real fills depend on order-book
  depth, spread, and latency, none of which are in this dataset. The
  sensitivity sweep exists precisely because the true cost is unknown.
- **Candles are not the market.** 15m OHLCV aggregates hide intra-candle
  path, spread, and liquidity. Next-open fills are an assumption, stated
  openly, not a reconstruction of achievable execution.
- **The archive can be revised.** Binance may correct historical archive
  files. The checksums above pin the exact bytes this project measured; if
  a re-download ever produces different hashes, that is a new dataset and
  results must be re-measured and re-labelled.
- **Past measurement is not a forecast.** A negative OOS result is not
  proof the strategy always loses, and a positive one would not be proof
  it wins. No accuracy, win-rate, or profit guarantee is made anywhere in
  this project.

## Reproducing the dataset

1. Download the three monthly zips listed under "Source" from
   `data.binance.vision` (spot monthly klines, `BTCUSDT`, `15m`), together
   with their `.CHECKSUM` files.
2. Verify each zip's SHA-256 against its `.CHECKSUM` file and against the
   table above. Stop on any mismatch.
3. Concatenate the monthly CSVs in chronological order, keep
   `open_time,open,high,low,close,volume`, and convert open times from
   microseconds to milliseconds.
4. Confirm 8,736 rows, 900,000 ms spacing, first/last rows as above, and
   the repo CSV SHA-256. Only then is the reproduction the same dataset.

Redistribution and use of the underlying archive data remain subject to
Binance's terms for `data.binance.vision`; the copy in this repo exists so
backtests and CI are reproducible offline, and it carries its provenance
with it for that reason.
