# CLI — Step 3 commands: `fetch`, `replay`, `backtest-summary`

The Step 3 binary is `trading-bot` (`crates/cli`, logic in
`crates/cli/src/main.rs`). It covers exactly one gated configuration —
**BTCUSDT, 15m candles, MA crossover fast 9 / slow 21** — against
Binance Spot **testnet only** (`testnet.binance.vision`).

Hard limits, true for every command on this page:

- **No API keys.** Nothing reads, asks for, or sends a key or signature.
  `fetch` is an unsigned public-data request.
- **No orders.** No command places, simulates placing, or prepares an
  order on any venue, testnet included.
- **Live is refused.** There is no flag, config value, or environment
  variable that points the CLI at a live Binance endpoint; the testnet
  host is fixed in the source. `trading-bot live` prints a refusal and
  exits 2 (see exit codes below).
- **No profit or accuracy claim.** Output numbers describe the input
  series and the modelled costs, nothing more. The committed fixture
  is synthetic (see below), so numbers computed from it describe
  invented prices.

Until GitHub Actions CI is green on the exact commit containing this
document, treat the behaviour below as written, not verified. CI never
depends on live network.

## Invocation shape

```text
trading-bot <fetch|replay|backtest-summary|status|kill|live> [options]
```

Options are space-separated pairs (`--limit 500`). The `--flag=value`
form is **not** supported by the binary's parser. Two parser behaviours
worth knowing before scripting against it:

- An unrecognised option is silently ignored, not an error.
- An option given without a following value silently falls back to its
  default.

An unrecognised *command* (or no command at all) prints the usage text
and exits 0 — it is treated as `help`, not as an error. Scripts that
need to detect typos should check the output text, not just the exit
code. (Stricter argument-parsing modules exist in the `tbe-cli`
library; until they are wired into the binary and CI-verified, the
behaviour above is the behaviour you get.)

Paths below are relative to the current working directory, so run the
binary from the repository root unless you pass explicit paths.

## `fetch` — testnet klines, no keys

```text
trading-bot fetch [--limit N] [--out PATH]
```

- Builds one fixed URL —
  `https://testnet.binance.vision/api/v3/klines?symbol=BTCUSDT&interval=15m&limit=N`
  — and delegates HTTPS to the system `curl` binary (the workspace has
  zero external crates). No shell is involved; the host, symbol, and
  interval cannot be changed by flag, config, or environment.
- `--limit N`: number of 15m candles, default 100, must be in
  `1..=1000`. Out-of-range or non-numeric values are an error (exit 3).
- `--out PATH`: where the raw JSON response is written, default
  `data/btcusdt_15m_testnet.json`. Parent directories are created.
- The response is parsed and validated **before** anything is written:
  non-empty, 15m-aligned open times, strictly increasing timestamps,
  and OHLCV sanity (high ≥ open/close ≥ low, positive open,
  non-negative volume). Malformed data is an error, never silently
  repaired, and no output file is produced from it.
- On success it also merges the candles into the persistent CSV store
  `data/btcusdt_15m_candles.csv` (deduplicated and sorted by open
  time), appends one line to `data/audit.log`, and prints:

  ```text
  fetch=ok source=binance-spot-testnet
  candles=<n> out=<path> store=data/btcusdt_15m_candles.csv stored_total=<n>
  ```

- Failure modes (all exit 3, message on stderr prefixed `error: `):
  `curl` not installed; network failure or non-2xx response — note
  that a live fetch from the build VM returned **HTTP 451**, meaning
  the testnet was unavailable from that network/region, and the error
  message says so; response that fails parsing or validation; output
  path not writable. A failed fetch writes no candle file. Fixture
  `replay` / `backtest-summary` still work when fetch cannot.

`fetch` is one-shot REST. There is no streaming, no WebSocket feed,
and no retry loop in Step 3.

## `replay` — deterministic MA-crossover replay

```text
trading-bot replay [--fixture PATH] [--fast N] [--slow N]
```

- `--fixture PATH`: klines JSON to replay, default
  `parity/btcusdt_15m_fixture.json`. The file may be the committed
  fixture or a file previously written by `fetch --out`; both are
  Binance klines JSON shape and go through the same validation as
  fetch (non-empty, 15m-aligned, strictly increasing, OHLCV sane).
  An unreadable or invalid file is an error (exit 3).
- `--fast N` / `--slow N`: SMA periods over close prices, defaults
  9 and 21, requiring `0 < fast < slow`. Anything else is an error
  (exit 3). BTCUSDT 15m 9/21 is the only gated configuration; other
  periods are accepted arithmetic, not a supported surface.
- Warm-up: no signal exists until the slow average does, so the first
  `slow - 1` bars (20 by default) produce nothing and are never seeded
  with future data. A bullish cross is the fast SMA moving from
  at-or-below to above the slow SMA between consecutive closed bars;
  a bearish cross is the reverse. Bars where the averages are exactly
  equal do not change the recorded side.
- Output, then one audit line appended to `data/audit.log`:

  ```text
  replay=ok symbol=BTCUSDT interval=15m candles=<n>
  strategy=ma-crossover fast=<fast> slow=<slow>
  event bar=<index> open_time_ms=<ms> signal=BULLISH_CROSS|BEARISH_CROSS close=<price> risk=OK
  crosses=<n> final_signal=LONG|SHORT
  ```

  One `event` line per cross, in bar order; zero crosses means zero
  event lines, which is success (exit 0), not an error. `final_signal`
  is `LONG` when fast > slow on the last bar, otherwise `SHORT` — a
  statement about the averages, not a position. Replay places no
  orders and applies no risk gating; the `risk=OK` field is a fixed
  label in Step 3, not a risk-engine verdict.
- Replay is deterministic: same file, same periods, same output.

### The fixture is synthetic

`parity/btcusdt_15m_fixture.json` holds 120 candles in Binance klines
JSON shape, generated 2026-12-19 and labelled synthetic
testnet-shaped data in `parity/README.md`. It is **not** recorded
market data — the build VM's live fetch returned HTTP 451, and CI
must not depend on live network. Replay or backtest numbers from this
fixture prove only that the arithmetic and plumbing behave. They say
nothing about BTCUSDT, the strategy, or profitability.

## `backtest-summary` — fees + slippage, no look-ahead

```text
trading-bot backtest-summary [--fixture PATH] [--fast N] [--slow N]
                             [--fee-bps N] [--slippage-bps N] [--equity N]
```

`backtest` is accepted as an alias. `--fixture`, `--fast`, and
`--slow` behave exactly as in `replay`, including defaults and
validation.

- `--fee-bps N`: fee per side in basis points, default 10.
- `--slippage-bps N`: adverse slippage per fill in basis points,
  default 5.
- `--equity N`: starting equity in quote units, default 10000.
- Fees and slippage must be ≥ 0 and equity > 0; violations and
  non-numeric values are errors (exit 3). The defaults are assumptions
  for arithmetic, not a claim about any venue's current rates.

Model, exactly as implemented: long-only, no look-ahead. A cross on
closed bar *t* fills at bar *t+1*'s open, adjusted adversely by
slippage; fees are charged on both legs. A bullish cross buys only
when flat; a bearish cross sells only when holding; it never shorts.
A cross on the final bar has no next bar and produces no fill. An open
position at the end is marked at the last close, not force-closed,
and does not count as a trade or a win. Max drawdown is sampled at
fill bars, not on every bar. Simulated trades are not passed through
the risk crate in Step 3 (no position cap, daily-loss limit, or
drawdown guard is applied to this summary).

Output, then one audit line appended to `data/audit.log`:

```text
backtest=ok fixture=synthetic-testnet-shaped symbol=BTCUSDT interval=15m
candles=<n> fast=<fast> slow=<slow> fee_bps=<n> slippage_bps=<n>
trades=<n> wins=<n> total_fees=<amount>
start_equity=<amount> final_equity=<amount> net_pct=<pct>
max_drawdown_pct=<pct> open_position_qty=<qty>
note=fixture result only; no profit or accuracy claim
```

The `fixture=synthetic-testnet-shaped` label and the closing `note=`
line print unconditionally, including when `--fixture` points at a
fetched file — read them as "this is a backtest over a file", not as
provenance detection. A summary with zero trades is success (exit 0).
Whatever `net_pct` prints, it is a measurement over the named input
file under the stated cost assumptions; on the committed synthetic
fixture it is not evidence about the strategy at all.

## The other commands, briefly

- `status` — prints testnet-only status, symbol/interval/strategy,
  `orders=disabled live=refused`. Exit 0.
- `kill` — prints that the kill switch is armed and no session is
  running. There is no long-running session in Step 3 for it to stop.
  Exit 0.
- `paper` — refused with an error message (paper trading lands in its
  own named step). Exit 3.
- `live` — refused: testnet/paper only until explicit owner approval.
  Exit 2. It connects nowhere.

## Exit codes

The binary today produces exactly three exit codes:

| Code | Meaning | Produced by |
| --- | --- | --- |
| 0 | Success | `fetch` / `replay` / `backtest-summary` completing (including zero crosses or zero trades), `status`, `kill`, and usage/help output for a missing or unrecognised command |
| 2 | Live trading refused | `live` only |
| 3 | Error | Everything else that fails: invalid option value, `--limit` outside `1..=1000`, `fast >= slow`, negative fee/slippage, non-positive equity, unreadable or invalid fixture, failed/unavailable testnet fetch (including HTTP 451), missing `curl`, unwritable output, and the `paper` refusal |

Error messages go to stderr prefixed with `error: ` (the `live`
refusal message is the one exception — it goes to stderr without the
prefix). Normal output goes to stdout as `key=value` lines, so
scripts can parse stdout and treat any non-zero exit as failure,
with 2 specifically meaning "live was refused", not a malfunction.

One honest caveat: the `tbe-cli` library also defines a richer
exit-code taxonomy (`crates/cli/src/cmd_exit_codes.rs` — usage 2,
data error 65, missing input 66, unavailable 69, software error 70,
temporary failure 75, permission 77, config 78, interrupted 130).
The Step 3 binary does **not** use it yet: `main` maps success to 0,
the `live` refusal to 2, and every other error to 3. Do not script
against the richer codes until the binary actually emits them and CI
verifies that on the exact commit. Note the collision to resolve when
that wiring happens: in the library taxonomy 2 means "usage error",
while in the binary today 2 means "live refused".

## Worked example (offline, from the repo root)

```bash
trading-bot status
trading-bot replay
trading-bot backtest-summary
trading-bot backtest-summary --fee-bps 10 --slippage-bps 5 --equity 10000
trading-bot live; echo "exit=$?"   # refusal, exit=2
```

`replay` and `backtest-summary` with no options run over the synthetic
fixture and need no network. `trading-bot fetch --limit 100` is the
only command here that touches the network, and only the Binance Spot
testnet, without keys; where the testnet is unreachable (as from the
build VM, HTTP 451) it fails with exit 3 and the fixture path above
remains the way to exercise the pipeline.
