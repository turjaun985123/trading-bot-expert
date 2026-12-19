# Dataset Provenance — Recorded BTCUSDT 15m Candles

The provenance chain for the recorded dataset used by the Step 4
recorded-data backtest and walk-forward: from Binance's public archive
zips, through their published checksums, to the single CSV committed in
this repository. Anyone with network access to the archive can re-derive
the repo file and check every hash in this document. Anyone without it
can still verify that the committed CSV is byte-for-byte the file this
document describes.

This dataset is recorded historical market data for backtesting only.
It changes no execution guardrail: execution remains Binance Spot
**testnet only**, with **no API keys, no orders**, and live endpoints
refused. Archive data is never used to place orders.

## The chain at a glance

```text
data.binance.vision (Binance public historical archive)
  spot monthly klines, BTCUSDT, 15m
        |
        |  three monthly zips, each verified against the
        |  .CHECKSUM file Binance publishes beside it
        v
BTCUSDT-15m-2026-09.zip   BTCUSDT-15m-2026-10.zip   BTCUSDT-15m-2026-11.zip
        |
        |  unzip, concatenate in chronological order,
        |  keep 6 columns, convert timestamps us -> ms,
        |  prepend one header row
        v
data/btcusdt_15m_recorded.csv   (committed; CI reads only this file)
```

Each arrow is checkable: the zips against Binance's checksums, the CSV
against the SHA-256 below, and the transformation by re-running it.

## Source

- **Publisher:** Binance public historical archive, `data.binance.vision`.
- **Series:** Spot monthly klines for `BTCUSDT` at the `15m` interval.
- **Files:** one zip per calendar month, named
  `BTCUSDT-15m-YYYY-MM.zip`, each with a companion `.CHECKSUM` file
  published by Binance in the same archive location.
- **Downloaded:** 2026-12-19, by the Step 4 coordinator.
- **Why the archive:** the Step 3 live fetch to
  `testnet.binance.vision` returned HTTP 451 from the build VM, so no
  recorded testnet capture exists (see `docs/FIXTURE.md`). The public
  archive is the recorded source instead. It needs no API key, and none
  was used.

Note the distinction this creates: these are recorded **live-market**
historical candles from Binance Spot, used offline for measurement.
That does not authorise live trading, live fetching by the bot, or any
order path; it is a static file in the repo, like a textbook table.

## Archive zip checksums

Each zip's SHA-256 was verified against the `.CHECKSUM` file Binance
publishes for it, at download time, before any transformation:

| Archive file | Candles | SHA-256 (verified vs Binance `.CHECKSUM`) |
| --- | ---: | --- |
| `BTCUSDT-15m-2026-09.zip` | 2880 | `0d452e884c1bdd20bbb414b8feab30753e8e9ebef3e8c821d8a54eef48859cd0` |
| `BTCUSDT-15m-2026-10.zip` | 2976 | `c361adf2edd04bd8231226c4bbc0db2b4eed7bd9de7ff17db07f275bc8c49846` |
| `BTCUSDT-15m-2026-11.zip` | 2880 | `627eae59704122637b3432f382a61f07aa1179a5fe84a10c8934911193523907` |

Candle counts follow the calendar: 96 fifteen-minute candles per day,
so September and November (30 days) contribute 2880 each and October
(31 days) contributes 2976. Total: **8736 candles**.

What a matching `.CHECKSUM` proves, and what it does not:

- It proves the downloaded bytes are the bytes Binance published for
  that month — no truncation, corruption, or substitution in transit.
- It does **not** independently prove the candles describe real trades.
  That rests on trusting Binance's archive. No second venue was
  cross-checked for Step 4, and this document does not claim otherwise.

## Transformation: zips to repo CSV

The committed file is a deterministic reduction of the three zips:

1. Unzip each monthly archive.
2. Concatenate the monthly candle rows in chronological order
   (September, then October, then November). No rows are added,
   removed, reordered, or interpolated.
3. Keep six columns per candle, in this order:
   `open_time_ms,open,high,low,close,volume`.
   The remaining archive kline fields (close time, quote-asset volume,
   trade count, taker-buy volumes, and the unused field) are dropped;
   the backtest and walk-forward do not use them.
4. Convert the archive's microsecond open-time timestamps to
   milliseconds (divide by 1000), matching the millisecond convention
   used elsewhere in this repo. Price and volume values are carried
   over as published; no rounding, rescaling, or adjustment is applied.
5. Prepend the single header row
   `open_time_ms,open,high,low,close,volume`.

Because fields are dropped in step 3, the transformation is one-way:
the CSV cannot be expanded back into the original zips. The hash chain
therefore attests in the forward direction only — re-download, verify,
re-transform, compare — which is the direction that matters for
auditing the committed file.

## The committed file

- **Path:** `data/btcusdt_15m_recorded.csv`
- **Size:** 555794 bytes; 8737 lines (1 header + 8736 candles).
- **SHA-256:**

  ```text
  d0dd4a9c2d6aea780f46fa0901f757aeb9678faa7c20485ba0c973d5c339a6ff
  ```

- **Coverage:** first candle opens 2026-09-01 00:00 UTC
  (`open_time_ms` 1788220800000); last candle opens 2026-11-30 23:45 UTC
  (`open_time_ms` 1796082300000) and closes at the end of November.
  That is 91 consecutive days.
- **Continuity:** consecutive `open_time_ms` values differ by exactly
  900000 ms (15 minutes) throughout — no gaps, no duplicates, verified
  over all 8736 rows.
- **Manifest:** `data/MANIFEST.md` sits beside the CSV and carries the
  same source, period, and hashes in short form. If the two ever
  disagree, that is a defect to fix, not a choice to pick from.

CI uses this committed file only. No CI job downloads the archive,
contacts Binance, or needs live network; the same bytes go in on every
run, so backtest and walk-forward outputs are deterministic and
reviewable as diffs.

## How to verify

Offline, against the committed file (no network, no keys):

```sh
sha256sum data/btcusdt_15m_recorded.csv
# expect: d0dd4a9c2d6aea780f46fa0901f757aeb9678faa7c20485ba0c973d5c339a6ff

wc -l data/btcusdt_15m_recorded.csv
# expect: 8737
```

Full re-derivation, from the publisher:

1. Download the three monthly zips and their `.CHECKSUM` files from
   the `data.binance.vision` spot monthly klines archive for
   `BTCUSDT` / `15m`.
2. Verify each zip against its `.CHECKSUM` file, and confirm the three
   hashes match the table above. A mismatch means Binance has
   republished a month or the download is corrupt; stop and
   investigate rather than proceeding — do not silently accept new
   bytes under an old provenance record.
3. Apply the five transformation steps above.
4. Confirm the result hashes to the repo CSV SHA-256 above. Any
   difference — line endings, column order, timestamp unit, a stray
   trailing newline — is a real difference in the dataset and must be
   resolved before results computed from either file are compared.

## Relationship to the synthetic fixture

This recorded dataset does not replace, merge with, or relabel the
Step 3 synthetic fixture (`parity/btcusdt_15m_fixture.json`, see
`docs/FIXTURE.md`). They are different kinds of data with different
jobs:

- The **synthetic fixture** exercises the parser, store, replay, and
  Rust/Pirbaba parity plumbing offline. Results over it prove plumbing,
  never strategy quality, and must always be labelled synthetic.
- This **recorded dataset** is what Step 4 backtest-depth and
  walk-forward measurements run over. Results over it are measurements
  of one strategy configuration on one recorded period — still not
  evidence of future performance (see Limits).

The two series are never mixed in one run, and no candle from either is
presented as belonging to the other.

## What measurements over this data mean

Step 4 runs a walk-forward over this file: 30-day train / 7-day test /
7-day step folds, MA fast/slow grid (fast in [5, 9, 12, 21], slow in
[21, 30, 50, 100], fast < slow) selected on the train window only,
out-of-sample metrics on each test window, fees 10 bps plus slippage
5 bps per side by default, cost sensitivity at 0/5/10/15/20 bps total
per side, closed-bar signals with next-open fills (no look-ahead),
long-only.

The coordinator's preliminary Python check over this dataset measured
8 folds with out-of-sample compounding of about -18% at 15 bps per
side, versus about -24% for buy-and-hold over the same span. That is a
measured loss on recorded data, reported as such: it is **not** a
profit claim, an accuracy claim, or evidence the strategy works. The
authoritative numbers are the ones the Rust implementation produces in
CI over the committed CSV; if they differ from the Python check, the
CI numbers stand and the discrepancy gets investigated, not averaged.

## Limits

- **One symbol, one venue, one period.** BTCUSDT on Binance Spot,
  September–November 2026. Nothing measured here generalises to other
  symbols, venues, timeframes, or market regimes without new data and
  new measurement.
- **Publisher trust.** Checksums prove the bytes match Binance's
  archive, not that the archive is a faithful record of trades. No
  independent cross-venue audit was performed.
- **Candles are not fills.** OHLCV bars carry no bid/ask spread, order
  book, or queue information. The fee-plus-slippage model (10 + 5 bps
  per side by default) is an assumption layered on top of this data,
  not something the data itself validates.
- **Archive mutability.** Binance can republish a monthly file; if a
  future download hashes differently, the provenance record must be
  updated in the same change as the data, with the reason stated.
  Silent data swaps under an unchanged hash table are falsification.
- **Past data, future silence.** A recorded period, however cleanly
  provenanced, says nothing about what BTCUSDT does next. Provenance
  guarantees the input was what we claim it was; it cannot guarantee
  the output means more than a measurement over that input.
