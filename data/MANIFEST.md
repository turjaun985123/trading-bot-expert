# Recorded dataset manifest — BTCUSDT 15m

Real recorded historical market data for backtest/walk-forward only.
Execution remains Binance Spot testnet-only; this archive data is never
used to place orders.

- Source: Binance public historical archive, `data.binance.vision`,
  spot monthly klines `BTCUSDT/15m`
- Period: 2025-12-01 00:00 UTC to 2026-11-30 23:45 UTC (365 days,
  12 months; extended in Step 5 from the Step 4 Sep–Nov 2026 set so
  uptrend, range and downtrend regimes are all present)
- Candles: 35040, no gaps (900000 ms spacing verified)
- Repo file: `data/btcusdt_15m_recorded.csv`
  columns `open_time_ms,open,high,low,close,volume`
  (archive microsecond timestamps converted to milliseconds;
  prices normalized to 2 decimal places, volume to 8)
- Repo CSV SHA-256:
  `c9a96984ce4b62734d082091c1778f9b5292aef49c9f6c383292210d2c0a6251`
- Monthly close-to-close returns (regime coverage): 2025-12 -1.4%,
  2026-01 -10.3%, 2026-02 -15.6%, 2026-03 +2.0%, 2026-04 +12.2%,
  2026-05 -3.7%, 2026-06 -20.6%, 2026-07 +7.2%, 2026-08 +24.8%,
  2026-09 +6.2%, 2026-10 -7.1%, 2026-11 -23.1%
- Source zip SHA-256 (verified against Binance `.CHECKSUM` files):
  - `BTCUSDT-15m-2025-12.zip`
    `a263be5b80c459621d1cd20018951289c64e08891b8425a1dd78c0ee1f490cea`
  - `BTCUSDT-15m-2026-01.zip`
    `545a4a8f7ed9aefb9f4d785778f76ae4ce2679c2929a62c10899fee96dec82fc`
  - `BTCUSDT-15m-2026-02.zip`
    `d09bac6fc336d31e943427071bcbf448f024d3116255edbbe5c9646993f700fe`
  - `BTCUSDT-15m-2026-03.zip`
    `1ecf7fcaffea810ee26e66eac1e3aa2f1fdf4d71330ea2cb2c5e6c0195c964a5`
  - `BTCUSDT-15m-2026-04.zip`
    `ba9adf37ba8dc020618db953888cb9a6e1ccc4f1ae62c026b2d99ed66e92b853`
  - `BTCUSDT-15m-2026-05.zip`
    `1df53032797db1ca7ab680d9aa726b6cd591e0b7ae0e13d6b5e1bbfd1bd04b8c`
  - `BTCUSDT-15m-2026-06.zip`
    `1380a9c33e1025bdd4bbe690fd1bb67e37ca8b57d50dfc2993ba36d9dc4a1c7d`
  - `BTCUSDT-15m-2026-07.zip`
    `b043676622c6abcf82eaa07d9c149028aead438636fba1ef97cd88bb6ce1bab4`
  - `BTCUSDT-15m-2026-08.zip`
    `c46dee1dac1460f9b0067175e282c98fd2b2e7506ae4d35f0a644d3c07b174fb`
  - `BTCUSDT-15m-2026-09.zip`
    `0d452e884c1bdd20bbb414b8feab30753e8e9ebef3e8c821d8a54eef48859cd0`
  - `BTCUSDT-15m-2026-10.zip`
    `c361adf2edd04bd8231226c4bbc0db2b4eed7bd9de7ff17db07f275bc8c49846`
  - `BTCUSDT-15m-2026-11.zip`
    `627eae59704122637b3432f382a61f07aa1179a5fe84a10c8934911193523907`
- Downloaded: 2026-09/10/11 zips on 2026-12-19 (Step 4);
  2025-12 to 2026-08 zips on 2026-12-19 (Step 5), all checksums
  matched the Binance `.CHECKSUM` files. No archive month in the
  12-month range was unavailable.
- The Step 4 Sep–Nov 2026 rows are byte-identical to the previous
  dataset tail, so the Step 4 parity slice (last 120 candles) is
  unchanged.
- CI uses this committed file only; CI never needs live network.
