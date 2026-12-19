# Recorded dataset manifest — BTCUSDT 15m

Real recorded historical market data for backtest/walk-forward only.
Execution remains Binance Spot testnet-only; this archive data is never
used to place orders.

- Source: Binance public historical archive, `data.binance.vision`,
  spot monthly klines `BTCUSDT/15m`
- Period: 2026-09-01 00:00 UTC to 2026-11-30 23:45 UTC (91 days)
- Candles: 8736, no gaps (900000 ms spacing verified)
- Repo file: `data/btcusdt_15m_recorded.csv`
  columns `open_time_ms,open,high,low,close,volume`
  (archive microsecond timestamps converted to milliseconds)
- Repo CSV SHA-256:
  `d0dd4a9c2d6aea780f46fa0901f757aeb9678faa7c20485ba0c973d5c339a6ff`
- Source zip SHA-256 (verified against Binance `.CHECKSUM` files):
  - `BTCUSDT-15m-2026-09.zip`
    `0d452e884c1bdd20bbb414b8feab30753e8e9ebef3e8c821d8a54eef48859cd0`
  - `BTCUSDT-15m-2026-10.zip`
    `c361adf2edd04bd8231226c4bbc0db2b4eed7bd9de7ff17db07f275bc8c49846`
  - `BTCUSDT-15m-2026-11.zip`
    `627eae59704122637b3432f382a61f07aa1179a5fe84a10c8934911193523907`
- Downloaded: 2026-12-19. Testnet fetch returned HTTP 451 from the
  build VM in Step 3, so the public archive is the recorded source.
- CI uses this committed file only; CI never needs live network.
