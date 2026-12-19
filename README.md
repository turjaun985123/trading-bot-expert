# Trading Bot Expert

Rust trading bot expert — CLI + GUI, risk-first, backtest + paper before live.

## Status (honest)

Step 3: BTCUSDT 15m MA crossover (fast 9 / slow 21) on Binance Spot
**testnet-only** market data — fetch, persistent candle store,
deterministic replay, and a fees+slippage backtest summary over a
labelled synthetic testnet-shaped fixture (live fetch from the build VM
returned HTTP 451; CI never depends on live network). No orders yet. Nothing here trades live money, there are no
API keys anywhere in this repo, and live Binance endpoints are unreachable:
the only default base URL is the Spot testnet, and enabling live trading
requires a future explicit approval step by the owner.

No accuracy or profit guarantee is made or implied. Accuracy claims will
only ever come from measured backtest / paper-trading results on named
data, with fees and slippage modelled.

## Market decision (2026-12-19, owner gate)

Crypto first — Binance testnet. The core stays market-agnostic behind a
broker trait so forex / stocks adapters can be added later without
rewriting the engine.

## Layout

- `crates/core` — candles, ticks, indicators, strategy signals, broker trait
- `crates/risk` — position sizing, loss/drawdown limits, kill switch rules
- `crates/backtest` — replay metrics, fees/slippage modelling helpers
- `crates/store` — audit log / storage model (SQLite lands in a later step)
- `crates/cli` — `trading-bot` binary: `fetch` (testnet klines via curl,
  no keys), `replay`, `backtest-summary`, `status`, `kill`; `live` refused
- `crates/gui` — GUI state/model shell crate. The real egui/eframe window
  lands in its named GUI step; this shell keeps the shared-engine model
  compiling on all CI platforms without duplicating CLI logic.
- `crates/brokers/binance` — Binance Spot testnet market-data types and
  endpoint configuration. Public data only; no keys, no signed requests.

## Verification

GitHub Actions CI is the only judge: `cargo fmt --check`, clippy with
`-D warnings`, tests, and build on Ubuntu, Windows, and macOS.

## License

No license chosen yet — the owner has not picked one. All rights reserved
until a license file is added.

## Two variants (owner order, 2026-12-19)

1. Rust variant — CLI + GUI (`crates/`), CI-verified on 3 OSes.
2. Pirbaba variant — Banglish source (`pirbaba/main.prr`), compiled with
   the released Pirbaba binary in CI, to dogfood Pirbaba on a real
   project. Same spec, same parity vectors (`parity/`): identical output
   from both variants is a CI gate. Pirbaba problems found are logged in
   `docs/PIRBABA_PROBLEMS.md` and sent to the Pirbaba creator chat.

## Step 4 — recorded-data walk-forward (2026-12-19)

Real recorded BTCUSDT 15m data, 2026-09-01 to 2026-11-30 (8736 candles,
no gaps), from the Binance public archive (`data.binance.vision`);
provenance and checksums in `data/MANIFEST.md`. Execution stays
testnet-only; archive data is backtest-only.

- `trading-bot dataset-verify` — rows, gaps, 15m alignment, SHA-256
- `trading-bot walk-forward [--csv]` — rolling train 30d / test 7d /
  step 7d, MA grid selected on train only, out-of-sample metrics,
  fees 10bps + slippage 5bps per side, sensitivity 0/5/10/15/20 bps
- Measured on that period: 8 folds, OOS compounded about **-18%** at
  15bps/side vs buy-and-hold about **-24%**. Negative is the honest
  result; no profit claim. See `docs/RESULTS_STEP4.md`.
- Pirbaba parity now also covers the last 480 recorded candles
  (identical integer-cents output from both variants, CI-gated).
