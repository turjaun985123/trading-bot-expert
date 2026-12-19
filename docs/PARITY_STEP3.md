# Parity vector — Step 3 definition (Rust vs Pirbaba Banglish)

Status as of 2026-12-19: this document defines the Step 3 parity vector
exactly as implemented in the tree. Until GitHub Actions CI is green on
the exact commit containing this document, both implementations, and
`parity/expected.txt`, parity is **unverified** — written is not working.
Nothing here is a profit or accuracy claim; the vector proves only that
two implementations of the same arithmetic agree on one fixture.

## Purpose

Trading Bot Expert is built twice from one spec: a Rust variant
(CLI + GUI) and a Pirbaba variant written in Banglish, to dogfood the
Pirbaba language on a real project. A parity vector is the contract that
keeps the two honest: same input, same algorithm, **byte-identical
stdout**, diffed in CI against a committed expected file. If the two
variants ever disagree, at least one of them is wrong, and CI goes red
instead of the divergence shipping silently.

The Step 3 vector is the owner's gated configuration: **BTCUSDT, 15m
candles, MA crossover fast SMA 9 / slow SMA 21**, over the committed
120-candle fixture. Binance Spot **testnet only**
(`testnet.binance.vision`); the vector itself touches no network, needs
**no API keys**, and places **no orders** — it is pure arithmetic over a
file. Live endpoints are refused everywhere in this project until the
owner orders otherwise in a named step.

## The vector, precisely

### Input

- Fixture: `parity/btcusdt_15m_fixture.json` — 120 candles in Binance
  klines JSON shape (array of 12-field rows; close price is field index
  4, a decimal string such as `"86640.00"`).
- The fixture is **synthetic testnet-shaped data, generated 2026-12-19
  and labelled as such** in `parity/README.md`. It is not recorded
  market data: a live fetch from the build VM to
  `testnet.binance.vision` returned HTTP 451, and CI must never depend
  on live network. Every number derived from it describes invented
  prices.
- Only the close prices enter the computation. Open, high, low, volume,
  and timestamps are present for shape fidelity and are ignored by both
  variants.

### How each variant consumes the input (known asymmetry)

- **Rust** (`crates/cli/src/bin/parity.rs`): reads the fixture path from
  argv (default `parity/btcusdt_15m_fixture.json`), tokenizes the JSON
  scalars, asserts the scalar count is a multiple of 12, and takes
  field 4 of each row as the close.
- **Pirbaba Banglish** (`pirbaba/main.prr`): embeds the same 120 close
  prices, already converted to integer cents, as an array literal,
  because Pirbaba std has no JSON parser yet (problem P2 in
  `docs/PIRBABA_PROBLEMS.md`). It does not read the fixture file.

So today parity proves the signal arithmetic matches, **not** that
Pirbaba can fetch or parse the fixture itself. The embedded array and
the fixture must be kept in sync by hand: changing one without the
other is exactly the kind of drift the CI diff exists to catch, because
the outputs would stop matching `parity/expected.txt`.

### Arithmetic (integer-only, by design)

Float formatting is the classic way two languages disagree on identical
math, so the vector uses integers end to end:

1. Each close is converted to **integer cents**: whole part × 100 plus
   the first two fractional digits, zero-padded (`"86640.00"` →
   `8664000`). Fractional digits beyond the second are truncated, not
   rounded. The fixture carries exactly two decimals, so truncation
   never bites on this vector; a future fixture with more precision
   must state its rounding rule before it becomes a vector.
2. SMA at bar `end` with period `p` is
   `sum(close_cents[end-p+1 ..= end]) * 100 / p`, integer division
   truncating toward zero. The reported unit is therefore
   cents×100 (i.e. the SMA price scaled by 10,000), which keeps two
   extra digits of the average without leaving integer math.
3. Fast period 9, slow period 21, both over closes. Periods are fixed
   constants in both parity programs — the `--fast` / `--slow` flags on
   the CLI `replay` command do not apply to the vector.
4. Warm-up: bars 0–19 produce nothing. Evaluation starts at bar index
   20, the first bar where the slow SMA exists. No future data seeds
   the warm-up.
5. Side at each evaluated bar: `1` if fast > slow, `2` if fast < slow,
   `0` if exactly equal. A **cross** is counted when the side changes
   between consecutive non-zero sides; equal bars neither count as a
   cross nor reset the recorded side.
6. Final signal from the last bar (index 119): `LONG` if fast > slow,
   `SHORT` if fast < slow, `FLAT` if exactly equal. This label
   describes the averages only; it is not a position, and neither
   variant opens, closes, or simulates an order from it.
7. Risk line: position 1 against max position 10, kill switch off,
   must pass. The Pirbaba variant evaluates this check in code and
   prints `RISK=BLOCKED` if it fails; the Rust parity binary currently
   prints `RISK=OK` unconditionally. That asymmetry is recorded here
   rather than hidden: on this vector the Rust side asserts the
   expected line, the Pirbaba side computes it. Tightening the Rust
   binary to compute the check is owed before the risk line is treated
   as evidence about the Rust risk path (the `risk` crate's own tests
   are the evidence for that today).

### Expected output

Both variants must print exactly these eight lines to stdout, in this
order, `KEY=value`, LF line endings, trailing newline after the last
line, nothing on stderr that matters to the diff (CI diffs stdout
only). This is the committed content of `parity/expected.txt`:

```text
SYMBOL=BTCUSDT
INTERVAL=15m
CANDLES=120
SIGNAL=SHORT
SMA_FAST_CENTS_X100=874291944
SMA_SLOW_CENTS_X100=874642871
CROSSES=5
RISK=OK
```

Field by field:

| Line | Meaning |
| --- | --- |
| `SYMBOL=BTCUSDT` | Gated symbol; a constant in both programs, not read from the fixture |
| `INTERVAL=15m` | Gated timeframe; likewise a constant |
| `CANDLES=120` | Number of closes consumed (Rust: rows parsed; Pirbaba: literal `120` matching its array) |
| `SIGNAL=SHORT` | Fast SMA below slow SMA on the final bar — a statement about averages, not a trade |
| `SMA_FAST_CENTS_X100=874291944` | Fast SMA(9) on the final bar, integer cents×100 (price ≈ 87429.1944) |
| `SMA_SLOW_CENTS_X100=874642871` | Slow SMA(21) on the final bar, integer cents×100 (price ≈ 87464.2871) |
| `CROSSES=5` | Side changes counted from bar 20 through bar 119 |
| `RISK=OK` | Position 1 ≤ max 10 and kill switch off (see the asymmetry note above) |

`SHORT` with 5 crosses over invented prices says nothing about
BTCUSDT, the strategy, or profitability. It is a fingerprint of the
arithmetic, chosen so any drift in either implementation changes it.

## How CI enforces it

The `pirbaba-parity` job in `.github/workflows/ci.yml` (Ubuntu) is the
only judge; no local run counts as proof.

1. Installs the released Pirbaba binary via the pirbaba-lang
   `install.sh` and prints its version.
2. Runs the Rust variant:
   `cargo run --quiet -p tbe-cli --bin parity -- parity/btcusdt_15m_fixture.json`
3. Runs the Pirbaba variant: `pirbaba chalao pirbaba/main.prr`
   (with `PIRBABA_HOME` set and the std tree copied beside the source,
   per the workflow).
4. `diff -u parity/expected.txt` against each output. Either diff
   non-empty fails the job.

CI has no live-network dependency for the vector itself: the fixture is
committed, and the only network use in the job is installing the
Pirbaba release. No API keys exist in the job, the code, or the
fixture, and nothing in the job can place an order.

## Changing the vector

`parity/expected.txt` is a contract, not a snapshot to refresh
reflexively. It changes only when the vector deliberately changes:

- **Fixture regenerated or replaced:** regenerate the Pirbaba embedded
  cents array from the same closes, recompute the expected output from
  one variant, and confirm the other variant independently produces it
  before committing. State in the commit and in `parity/README.md`
  whether the new fixture is synthetic or recorded, and if recorded,
  from where (testnet only) and when.
- **Algorithm change** (periods, cross rule, scaling, risk rule):
  change both implementations and this document in the same commit;
  the expected file follows from the new definition, never the other
  way round.
- **A diff failure with no intended change** is a bug in whichever
  variant moved. Do not edit `expected.txt` to make CI green; find
  which side diverged from this definition and fix that side. If the
  divergence is a Pirbaba compiler/stdlib problem, log it in
  `docs/PIRBABA_PROBLEMS.md` with a minimal repro for the Pirbaba
  creator chat — this repo never patches the Pirbaba compiler.

## What parity does and does not prove

Proves, when the CI job is green on the exact commit:

- Both variants implement the same SMA/cross/signal arithmetic,
  including warm-up, equal-bar handling, and integer truncation.
- The Pirbaba Banglish variant can express and run this slice of the
  bot today, with the released binary CI installs.
- The fixture, the embedded cents array, and the expected output are
  mutually consistent.

Does not prove:

- Anything about real BTCUSDT prices or strategy performance — the
  fixture is synthetic (HTTP 451 blocked the live testnet fetch from
  the build VM; a manual fetch from a reachable network is still
  owed, and even then it would be testnet data).
- That Pirbaba can fetch testnet klines or parse JSON — blocked on
  std gaps P2 (JSON) and P3 (HTTP helper); the closes are embedded.
- That the CLI `replay` / `backtest-summary` paths agree with the
  vector: they use `f64` arithmetic in the binary and are covered by
  their own tests, not by this diff. The vector's integer path is the
  reference definition; consolidating the CLI onto shared library
  arithmetic is later work, not a Step 3 claim.
- Risk gating of real or simulated trades: the risk line is one
  position-cap/kill-switch check with fixed inputs, and the Rust side
  currently prints it unconditionally (see above). No orders exist to
  gate in Step 3.
- The Step 2 fixture (`parity/candles.csv`, 12 closes) is history, not
  part of this vector; nothing diffs against it in Step 3.

## Safety restated

Testnet only (`testnet.binance.vision`), public data only, no API keys
or signed requests anywhere in either variant, no order placement live
or testnet, `live` refused by the CLI. A parity vector that needed a
key, a live endpoint, or an order would be a different project than
the one the owner gated, and it does not start without his explicit
order in a named step.

See `parity/README.md` for the fixture contract, `docs/STEP3.md` for
the step overview and gates, and `docs/PIRBABA_PROBLEMS.md` for the
std gaps (P2 JSON first) that keep the Pirbaba side embedding its
input.
