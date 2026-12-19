# Parity vectors

Same candle fixture, same signal output, both variants (Rust + Pirbaba
Banglish). Rule: SMA(3) vs SMA(5) on the last closes, integer math scaled
x100 so float formatting can never drift between variants; risk rule:
position 1 unit against a max of 10 with kill switch off must pass.

- `candles.csv` — close prices, one per line under the header
- `expected.txt` — exact stdout both variants must produce
- Rust: `cargo run -p tbe-cli --bin parity -- parity/candles.csv`
- Pirbaba: `pirbaba chalao pirbaba/main.prr` (fixture closes embedded as an
  array literal today; see docs/PIRBABA_PROBLEMS.md P2 for why)
CI diffs both outputs against `expected.txt`.
