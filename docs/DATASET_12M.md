# Dataset — 12-Month Recorded BTCUSDT 15m Candles (Step 5)

Provenance for the extended recorded dataset used by Step 5 strategy-depth
measurement: twelve calendar months of BTCUSDT 15-minute spot candles,
2025-12-01 through 2026-11-30, from Binance's public historical archive,
checksum-verified at download. This document records where the data came
from, which months it contains, how its integrity is checked, and how its
months differ by market regime. Measured values that only the coordinator's
download and measurement pass can supply are marked
`measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md` and must be filled in from that pass — never
estimated, and never copied from a different dataset.

This dataset is recorded historical market data for offline backtesting
only. It changes no execution guardrail: execution remains Binance Spot
**testnet only**, with **no API keys, no orders**, and live endpoints
refused. Archive data is never used to place orders, and nothing measured
over it is a profit or accuracy claim.

## Why twelve months

Step 4 measured over September–November 2026 only
(`docs/DATASET_PROVENANCE.md`, `docs/RECORDED_DATA.md`): one sustained
downtrend, 8,736 candles, 8 walk-forward folds. A long-only rule measured
in a single falling regime mostly measures how much of the fall it avoided;
it says little about ranging or rising markets, and it cannot fairly test
mean-reversion or regime-filtered strategies at all.

Step 5 therefore extends the recorded series to a full year so the
walk-forward (train 30d / test 7d / step 7d, 47 folds) spans more than one
regime, and so the three strategy families — MA crossover, RSI
mean-reversion, and RSI with a regime filter — plus buy-and-hold are
compared over the same, longer, out-of-sample span. A longer dataset
reduces single-regime bias; it does not remove it. Twelve months of one
symbol on one venue is still one sample of history (see Limits).

## Source and provenance chain

- **Publisher:** Binance public historical archive, `data.binance.vision`.
- **Series:** Spot monthly klines for `BTCUSDT` at the `15m` interval.
- **Files:** one zip per calendar month, named `BTCUSDT-15m-YYYY-MM.zip`,
  each with a companion `.CHECKSUM` file published by Binance in the same
  archive location.
- **Downloaded:** 2026-12-19.
- **Keys:** none. The archive is public; no API key was used or needed.

```text
data.binance.vision (Binance public historical archive)
  spot monthly klines, BTCUSDT, 15m
        |
        |  twelve monthly zips (2025-12 .. 2026-11), each verified
        |  against the .CHECKSUM file Binance publishes beside it
        v
BTCUSDT-15m-2025-12.zip ... BTCUSDT-15m-2026-11.zip
        |
        |  unzip, concatenate in chronological order,
        |  keep 6 columns, convert timestamps us -> ms,
        |  prepend one header row
        v
committed 12-month CSV   (CI reads only this file; no CI download)
```

Note the distinction, as in Step 4: these are recorded **live-market**
historical candles from Binance Spot, used offline for measurement. That
does not authorise live trading, live fetching by the bot, or any order
path. It is a static file in the repo.

## Months and candle counts

Coverage is twelve complete calendar months with no partial month at either
end: first candle opens 2025-12-01 00:00 UTC, last candle opens
2026-11-30 23:45 UTC and closes at 2026-12-01 00:00 UTC. At 96
fifteen-minute candles per day, the per-month counts follow the calendar:

| Month | Days | Candles | Archive file |
| --- | ---: | ---: | --- |
| 2025-12 | 31 | 2976 | `BTCUSDT-15m-2025-12.zip` |
| 2026-01 | 31 | 2976 | `BTCUSDT-15m-2026-01.zip` |
| 2026-02 | 28 | 2688 | `BTCUSDT-15m-2026-02.zip` |
| 2026-03 | 31 | 2976 | `BTCUSDT-15m-2026-03.zip` |
| 2026-04 | 30 | 2880 | `BTCUSDT-15m-2026-04.zip` |
| 2026-05 | 31 | 2976 | `BTCUSDT-15m-2026-05.zip` |
| 2026-06 | 30 | 2880 | `BTCUSDT-15m-2026-06.zip` |
| 2026-07 | 31 | 2976 | `BTCUSDT-15m-2026-07.zip` |
| 2026-08 | 31 | 2976 | `BTCUSDT-15m-2026-08.zip` |
| 2026-09 | 30 | 2880 | `BTCUSDT-15m-2026-09.zip` |
| 2026-10 | 31 | 2976 | `BTCUSDT-15m-2026-10.zip` |
| 2026-11 | 30 | 2880 | `BTCUSDT-15m-2026-11.zip` |
| **Total** | **365** | **35040** | |

These counts are calendar arithmetic, and the committed file must match
them exactly: 35,040 candle rows plus one header row, consecutive
`open_time_ms` values differing by exactly 900,000 ms throughout — no
gaps, no duplicates, no out-of-order rows. Any deviation is a defect in
the dataset build, to be investigated before any Step 5 number computed
over the file is trusted.

## Checksums

Integrity is anchored at two levels, as in Step 4: Binance's published
checksums for the source zips, and a repo checksum for the derived CSV.
Each zip's SHA-256 is verified against its `.CHECKSUM` file at download
time, before any transformation. The verified hashes are recorded here by
the coordinator from the actual download:

| Archive file | SHA-256 (verified vs Binance `.CHECKSUM`) |
| --- | --- |
| `BTCUSDT-15m-2025-12.zip` | `a263be5b80c459621d1cd20018951289c64e08891b8425a1dd78c0ee1f490cea` |
| `BTCUSDT-15m-2026-01.zip` | `545a4a8f7ed9aefb9f4d785778f76ae4ce2679c2929a62c10899fee96dec82fc` |
| `BTCUSDT-15m-2026-02.zip` | `d09bac6fc336d31e943427071bcbf448f024d3116255edbbe5c9646993f700fe` |
| `BTCUSDT-15m-2026-03.zip` | `1ecf7fcaffea810ee26e66eac1e3aa2f1fdf4d71330ea2cb2c5e6c0195c964a5` |
| `BTCUSDT-15m-2026-04.zip` | `ba9adf37ba8dc020618db953888cb9a6e1ccc4f1ae62c026b2d99ed66e92b853` |
| `BTCUSDT-15m-2026-05.zip` | `1df53032797db1ca7ab680d9aa726b6cd591e0b7ae0e13d6b5e1bbfd1bd04b8c` |
| `BTCUSDT-15m-2026-06.zip` | `1380a9c33e1025bdd4bbe690fd1bb67e37ca8b57d50dfc2993ba36d9dc4a1c7d` |
| `BTCUSDT-15m-2026-07.zip` | `b043676622c6abcf82eaa07d9c149028aead438636fba1ef97cd88bb6ce1bab4` |
| `BTCUSDT-15m-2026-08.zip` | `c46dee1dac1460f9b0067175e282c98fd2b2e7506ae4d35f0a644d3c07b174fb` |
| `BTCUSDT-15m-2026-09.zip` | `0d452e884c1bdd20bbb414b8feab30753e8e9ebef3e8c821d8a54eef48859cd0` |
| `BTCUSDT-15m-2026-10.zip` | `c361adf2edd04bd8231226c4bbc0db2b4eed7bd9de7ff17db07f275bc8c49846` |
| `BTCUSDT-15m-2026-11.zip` | `627eae59704122637b3432f382a61f07aa1179a5fe84a10c8934911193523907` |

The September–November 2026 zips overlap the Step 4 dataset. If the Step 5
download of those three months hashes identically to the Step 4 record in
`docs/DATASET_PROVENANCE.md`, the coordinator should say so explicitly
here; if any of them differs, Binance has republished that month, and the
difference — and its effect on comparability with Step 4 results — must be
stated, not silently absorbed.

The committed derived CSV:

- **Path:** `data/btcusdt_15m_recorded.csv`
- **Size / line count:** 2,193,917 bytes / 35,041 lines
  (expected: 35,041 lines = 1 header + 35,040 candles)
- **SHA-256:** `c9a96984ce4b62734d082091c1778f9b5292aef49c9f6c383292210d2c0a6251`
- **First / last rows:** 2025-12-01 00:00 UTC close 88920.00 / 2026-11-30 23:45 UTC close 59612.76

What a matching `.CHECKSUM` proves, and what it does not:

- It proves the downloaded bytes are the bytes Binance published for that
  month — no truncation, corruption, or substitution in transit.
- It does **not** independently prove the candles describe real trades.
  That rests on trusting Binance's archive. No second venue was
  cross-checked, and this document does not claim otherwise.

CI uses the committed CSV only. No CI job downloads the archive, contacts
Binance, or needs network access or keys; the same bytes go in on every
run, so Step 5 outputs are deterministic and reviewable as diffs.
Re-downloading is a deliberate, manual act that must update this document
and every cited result in the same change.

## Transformation: zips to repo CSV

The same deterministic reduction as Step 4, applied to twelve months
instead of three:

1. Unzip each monthly archive.
2. Concatenate the monthly candle rows in chronological order
   (2025-12 through 2026-11). No rows are added, removed, reordered, or
   interpolated.
3. Keep six columns per candle, in this order:
   `open_time_ms,open,high,low,close,volume`. The remaining archive kline
   fields (close time, quote-asset volume, trade count, taker-buy volumes,
   and the unused field) are dropped; the strategies do not use them.
4. Convert the archive's microsecond open-time timestamps to milliseconds
   (divide by 1000), matching the millisecond convention used elsewhere in
   this repo. Price and volume values are carried over as published; no
   rounding, rescaling, or adjustment is applied.
5. Prepend the single header row
   `open_time_ms,open,high,low,close,volume`.

Because fields are dropped in step 3, the transformation is one-way: the
CSV cannot be expanded back into the original zips. The hash chain attests
in the forward direction only — re-download, verify, re-transform,
compare — which is the direction that matters for auditing the committed
file.

## Regime months

The point of the extension is regime coverage, so the regimes present in
the twelve months must be described from measurement, not assumed from
the calendar. The coordinator's measurement pass fills in one row per
month from the committed CSV:

| Month | Close-to-close return | Regime label | Notes |
| --- | --- | --- | --- |
| 2025-12 | -1.4% | range | measured close-to-close |
| 2026-01 | -10.3% | downtrend | measured close-to-close |
| 2026-02 | -15.6% | downtrend | measured close-to-close |
| 2026-03 | +2.0% | range | measured close-to-close |
| 2026-04 | +12.2% | uptrend | measured close-to-close |
| 2026-05 | -3.7% | range | measured close-to-close |
| 2026-06 | -20.6% | downtrend | measured close-to-close |
| 2026-07 | +7.2% | uptrend | measured close-to-close |
| 2026-08 | +24.8% | uptrend | measured close-to-close |
| 2026-09 | +6.2% | downtrend (part of the Step 4 span) | see below |
| 2026-10 | -7.1% | downtrend (part of the Step 4 span) | see below |
| 2026-11 | -23.1% | downtrend (part of the Step 4 span) | see below |

Rules for filling this table in:

- **Labels come from stated, mechanical criteria**, applied uniformly to
  every month — for example the sign and size of the month's
  close-to-close return, the EMA200 slope over the month, and the share of
  the month with ADX14 below 25 (ranging) — with the criteria written next
  to the table. A label assigned by eye after seeing strategy results is
  not a regime description; it is a rationalisation.
- **The only regime fact already on record** is the Step 4 span:
  September–November 2026 was a sustained downtrend, with BTCUSDT falling
  from roughly 78,600 USDT to roughly 59,600 USDT across those three
  months (`docs/RECORDED_DATA.md`). The regime character of
  December 2025 – August 2026 is **not** asserted anywhere in this
  document until the coordinator measures it. In particular, nobody should
  describe the twelve months as "covering bull, bear, and ranging
  markets" until the filled-in table shows that they do.
- **Regime labels describe the data; they do not select it.** No month is
  dropped, down-weighted, or re-labelled because a strategy did badly in
  it. Per-regime breakdowns of results, if reported, use these labels as
  fixed before the results were examined.
- Months are a coarse grid. A regime change mid-month, or a violent week
  inside a flat month, is invisible at this resolution; the Notes column
  is where the coordinator records such structure when the measurement
  shows it, with numbers, not adjectives.

## Relationship to the Step 4 dataset and the synthetic fixture

- **Step 4 recorded dataset** (`data/btcusdt_15m_recorded.csv`,
  Sep–Nov 2026): its three months are the final quarter of this dataset.
  Step 5 results therefore **overlap** Step 4's measurement span; they are
  not an independent replication of it, and agreement between Step 4 and
  Step 5 numbers over the shared months is expected arithmetic, not
  corroboration. The new information in Step 5 comes from
  December 2025 – August 2026 and from the longer walk-forward.
- **Step 3 synthetic fixture** (`parity/btcusdt_15m_fixture.json`, see
  `docs/FIXTURE.md`): unchanged, still synthetic, still plumbing-only. It
  is never merged with, or presented as part of, this recorded series.

## How Step 5 uses it

Walk-forward over the full twelve months: train 30 days / test 7 days /
step 7 days, 47 folds, parameters selected on the train window only,
long-only, signals on closed bars with next-open fills (no look-ahead),
fees 10 bps plus slippage 5 bps per side by default, cost sensitivity at
0/5/10/15/20 bps total per side. Compared on the same folds:

- MA crossover, fast in [5, 9, 12, 21] × slow in [21, 30, 50, 100],
  fast < slow (15 pairs);
- RSI mean-reversion (Wilder RSI, period in [7, 14], buy cross below
  [25, 30, 35], exit RSI >= [50, 60] or 300 bps stop-loss or 96-bar
  max-hold; 12 combinations);
- RSI plus regime filter (the same 12 × [EMA200 slope up over 96 bars,
  ADX14 < 25 ranging, ATR14/close <= 0.004 volatility gate];
  36 combinations);
- buy-and-hold benchmark per fold.

**Pass gate:** a strategy passes only if its out-of-sample compounded
return is positive after costs. A negative result is reported as negative,
for every family, including the new ones. Beating buy-and-hold while
losing money is not a pass, and no result over this dataset — positive or
negative — is a profit, accuracy, or future-performance claim.

## How to verify

Offline, against the committed file (no network, no keys):

```sh
sha256sum <committed 12-month CSV path>
# expect: the SHA-256 recorded above

wc -l <committed 12-month CSV path>
# expect: 35041
```

Full re-derivation, from the publisher:

1. Download the twelve monthly zips and their `.CHECKSUM` files from the
   `data.binance.vision` spot monthly klines archive for `BTCUSDT` / `15m`.
2. Verify each zip against its `.CHECKSUM` file, and confirm the twelve
   hashes match the table above. A mismatch means Binance has republished
   a month or the download is corrupt; stop and investigate rather than
   proceeding — do not silently accept new bytes under an old provenance
   record.
3. Apply the five transformation steps above.
4. Confirm 35,040 rows, 900,000 ms spacing, first open 2025-12-01 00:00
   UTC, last open 2026-11-30 23:45 UTC, and the repo CSV SHA-256 above.
   Any difference — line endings, column order, timestamp unit, a stray
   trailing newline — is a real difference in the dataset and must be
   resolved before results computed from either file are compared.

## Limits

- **One symbol, one venue, one year.** BTCUSDT on Binance Spot,
  December 2025 – November 2026. Twelve months is more regimes than three,
  not all regimes: a year without a true mania or a true capitulation
  measures neither, whatever the filled-in regime table shows. Nothing
  here generalises to other symbols, venues, or timeframes without new
  data and new measurement.
- **Overlap with Step 4.** The final quarter is the Step 4 dataset's span,
  so Step 5 is an extension, not an independent sample (see above).
- **Publisher trust.** Checksums prove the bytes match Binance's archive,
  not that the archive is a faithful record of trades. No independent
  cross-venue audit was performed.
- **Candles are not fills.** OHLCV bars carry no bid/ask spread, order
  book, or queue information. The fee-plus-slippage model (10 + 5 bps per
  side by default) is an assumption layered on top of this data, not
  something the data itself validates; the 0/5/10/15/20 bps sensitivity
  sweep exists because the true cost is unknown.
- **Archive mutability.** Binance can republish a monthly file; if a
  future download hashes differently, the provenance record must be
  updated in the same change as the data, with the reason stated. Silent
  data swaps under an unchanged hash table are falsification.
- **Selection is contained, not eliminated.** Parameters are chosen on
  train windows only, but the strategy families, grids, window sizes, and
  this dataset's span were chosen by humans who could see the period.
  Out-of-sample here means "not used for parameter selection", not
  "guaranteed to generalise" — and with 63 parameter combinations across
  the three families, the best-looking one is expected to flatter itself
  by selection alone.
- **Past data, future silence.** A recorded year, however cleanly
  provenanced, says nothing about what BTCUSDT does next. Provenance
  guarantees the input was what we claim it was; it cannot guarantee the
  output means more than a measurement over that input.
