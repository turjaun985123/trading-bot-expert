# Parity vectors

Same fixture, same signal output, both variants (Rust + Pirbaba Banglish).

Step 3 vector: BTCUSDT 15m MA crossover (fast 9 / slow 21) over
`btcusdt_15m_fixture.json` — 120 candles in Binance klines JSON shape.
The fixture is **synthetic testnet-shaped data, generated 2026-12-19**,
not recorded market data: a live fetch from the build VM to
`testnet.binance.vision` returned HTTP 451, and CI must never depend on
live network. Close prices are compared in integer cents (SMA x100) so
float formatting can never drift between variants; crosses are counted
from bar 21 onward; risk rule: position 1 against max 10, kill switch
off, must pass.

- `btcusdt_15m_fixture.json` — klines-shaped fixture (synthetic, labelled)
- `candles.csv` — Step 2 fixture, kept for history
- `expected.txt` — exact stdout both variants must produce
- Rust: `cargo run -p tbe-cli --bin parity -- parity/btcusdt_15m_fixture.json`
- Pirbaba: `pirbaba chalao pirbaba/main.prr` (close cents embedded as an
  array literal today; see docs/PIRBABA_PROBLEMS.md P2 for why)

CI diffs both outputs against `expected.txt`.
